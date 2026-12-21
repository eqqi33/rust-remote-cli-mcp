package com.rustremote.desktop

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.net.Uri
import android.util.Base64
import com.rustremote.desktop.data.device.AndroidClipboardHelper
import com.rustremote.desktop.data.device.AndroidFileTransferHelper
import com.rustremote.desktop.data.media.RemoteAudioController
import com.rustremote.desktop.data.network.FrameCodec
import com.rustremote.desktop.domain.model.RemoteFileEntry
import com.rustremote.desktop.domain.model.RemoteFileList
import com.rustremote.desktop.domain.model.RemoteUiState
import com.rustremote.desktop.ui.i18n.AppLanguage
import com.rustremote.desktop.ui.i18n.AppStrings
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject
import java.io.DataInputStream
import java.io.DataOutputStream
import java.util.UUID
import java.util.concurrent.atomic.AtomicReference
import javax.net.ssl.SSLSocket

class RemoteDesktopClient(
    private val appContext: Context,
    private val store: CryptoStore,
) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val clipboardHelper = AndroidClipboardHelper(appContext)
    private val fileHelper = AndroidFileTransferHelper(appContext)

    private val _state = MutableStateFlow<RemoteUiState>(RemoteUiState.Idle)
    val state: StateFlow<RemoteUiState> = _state

    val frameLock = Any()

    @Volatile
    var backingBmp: Bitmap? = null
        private set

    private val _frameSeq = MutableStateFlow(0L)
    val frameSeq: StateFlow<Long> = _frameSeq

    private val _fileList = MutableStateFlow<RemoteFileList?>(null)
    val fileList: StateFlow<RemoteFileList?> = _fileList

    private val _toastMsg = MutableStateFlow<String?>(null)
    val toastMsg: StateFlow<String?> = _toastMsg

    private val _audioEnabled = MutableStateFlow(false)
    val audioEnabled: StateFlow<Boolean> = _audioEnabled

    private val _cameraActive = MutableStateFlow(false)
    val cameraActive: StateFlow<Boolean> = _cameraActive

    private val _talkbackUnlocked = MutableStateFlow(false)
    val talkbackUnlocked: StateFlow<Boolean> = _talkbackUnlocked

    private val _cameraFrame = MutableStateFlow<Bitmap?>(null)
    val cameraFrame: StateFlow<Bitmap?> = _cameraFrame

    private val _hostAllowCamera = MutableStateFlow(false)
    val hostAllowCamera: StateFlow<Boolean> = _hostAllowCamera

    private val _hostAllowTalkback = MutableStateFlow(false)
    val hostAllowTalkback: StateFlow<Boolean> = _hostAllowTalkback

    @Volatile
    private var activeNonce: ByteArray? = null

    @Volatile
    private var activeTlsFp: String = ""

    @Volatile
    private var activeSocket: SSLSocket? = null

    @Volatile
    private var activeOut: DataOutputStream? = null

    @Volatile
    private var activeIsWs: Boolean = false

    @Volatile
    private var lastSyncedClipboard: String = ""

    private val writeLock = Any()
    private val controlChannel = Channel<Pair<Byte, ByteArray>>(capacity = 128)
    private val pendingMove = AtomicReference<ByteArray?>(null)
    private val writeWake = Channel<Unit>(capacity = Channel.CONFLATED)

    private val audioController = RemoteAudioController(
        scope = scope,
        onSendMicChunk = { chunk ->
            controlChannel.trySend(FrameCodec.FRAME_MIC to chunk)
            writeWake.trySend(Unit)
        },
        onMicOpenFailed = { _toastMsg.value = tr().toastMicOpenFailed },
    )

    private fun tr(): AppStrings = AppLanguage.fromCode(store.getLanguageCode()).strings()

    val pttTransmitting: StateFlow<Boolean> = audioController.pttTransmitting

    init {
        // Dedicated single-consumer writer: FIFO for clicks/keys/JSON + latest-only coalescing for pointer moves
        scope.launch {
            for (ignored in writeWake) {
                while (true) {
                    val item = controlChannel.tryReceive().getOrNull() ?: break
                    val out = activeOut ?: continue
                    try {
                        synchronized(writeLock) {
                            FrameCodec.writeFrame(out, item.first, item.second, activeIsWs)
                        }
                    } catch (_: Exception) {
                    }
                }
                val move = pendingMove.getAndSet(null)
                if (move != null) {
                    val out = activeOut
                    if (out != null) {
                        try {
                            synchronized(writeLock) {
                                FrameCodec.writeFrame(out, FrameCodec.FRAME_PTR, move, activeIsWs)
                            }
                        } catch (_: Exception) {
                        }
                    }
                }
            }
        }
    }

    fun clearMessage() {
        if (_state.value is RemoteUiState.Error || _state.value is RemoteUiState.EnrolledOk) {
            _state.value = RemoteUiState.Idle
        }
    }

    fun clearToast() {
        _toastMsg.value = null
    }

    fun enroll(payload: EnrollmentPayload, totpCode: String, onSuccess: () -> Unit) {
        scope.launch {
            _state.value = RemoteUiState.Busy(tr().busyVerifyingEnroll)
            var sock: SSLSocket? = null
            try {
                val isWs = CryptoStore.isWebSocketEndpoint(payload.ip, payload.port)
                sock = if (isWs) {
                    CryptoStore.openWebSocketTlsSocket(payload.ip, payload.port)
                } else {
                    CryptoStore.openPinnedTlsSocket(payload.ip, payload.port, payload.tlsFp)
                }
                val input = DataInputStream(sock.inputStream)
                val output = DataOutputStream(sock.outputStream)

                val (_, challengeBytes) = FrameCodec.readFrame(input, isWs)
                val challengeObj = JSONObject(String(challengeBytes, Charsets.UTF_8))
                if (challengeObj.optString("type") != "challenge") {
                    throw IllegalStateException(tr().errorUnexpectedHandshake)
                }
                val nonce = Base64.decode(challengeObj.getString("nonce_b64"), Base64.NO_WRAP)

                val cleanToken = payload.enrollToken.trim()
                val cleanTotp = totpCode.trim()
                val popMsg = FrameCodec.buildBoundPayload(
                    "RUST-REMOTE-ENROLL-V1|",
                    nonce,
                    payload.tlsFp.trim(),
                    cleanToken,
                    cleanTotp,
                )
                val popSigB64 = store.signBase64(popMsg)

                val req = JSONObject().apply {
                    put("type", "enroll")
                    put("enroll_token", cleanToken)
                    put("device_id", store.deviceId())
                    put("device_name", store.deviceName())
                    put("ed25519_pubkey_b64", store.publicKeyBase64())
                    put("signature_b64", popSigB64)
                    put("totp_code", cleanTotp)
                }
                FrameCodec.writeFrame(output, FrameCodec.FRAME_JSON, req.toString().toByteArray(Charsets.UTF_8), isWs)

                val (_, respBytes) = FrameCodec.readFrame(input, isWs)
                val resp = JSONObject(String(respBytes, Charsets.UTF_8))
                if (resp.optString("type") == "enrolled" && resp.optBoolean("ok", false)) {
                    store.saveEnrolledHost(
                        EnrolledHost(
                            host = resp.optString("host", payload.host),
                            ip = payload.ip,
                            port = payload.port,
                            tlsFp = payload.tlsFp,
                            deviceId = store.deviceId(),
                            rendezvousUrl = resp.optString("rendezvous_url", ""),
                            rendezvousTopic = resp.optString("rendezvous_topic", ""),
                            rendezvousKeyB64 = resp.optString("rendezvous_key_b64", ""),
                        )
                    )
                    _state.value = RemoteUiState.EnrolledOk(payload.host)
                    withContext(Dispatchers.Main) {
                        onSuccess()
                    }
                } else {
                    val msg = resp.optString("message", tr().errorEnrollRejected)
                    _state.value = RemoteUiState.Error(msg)
                }
            } catch (e: Exception) {
                _state.value = RemoteUiState.Error(e.message ?: tr().errorEnrollFailed)
            } finally {
                try {
                    sock?.close()
                } catch (_: Exception) {
                }
            }
        }
    }

    fun connect(host: EnrolledHost, totpCode: String, sessionCode: String) {
        disconnect()
        scope.launch {
            var activeHost = host
            if (host.rendezvousTopic.isNotBlank() && host.rendezvousKeyB64.isNotBlank()) {
                _state.value = RemoteUiState.Busy(tr().busyFetchingTunnel)
                val latest = CryptoStore.fetchLatestEndpoint(
                    host.rendezvousUrl.ifBlank { "https://ntfy.sh" },
                    host.rendezvousTopic,
                    host.rendezvousKeyB64,
                )
                if (latest != null && (latest.first != host.ip || latest.second != host.port)) {
                    activeHost = host.copy(ip = latest.first, port = latest.second)
                    store.saveEnrolledHost(activeHost)
                    _toastMsg.value = tr().toastTunnelUpdated(latest.first, latest.second)
                }
            }
            _state.value = RemoteUiState.Busy(tr().busyConnecting(activeHost.ip, activeHost.port))
            try {
                val isWs = CryptoStore.isWebSocketEndpoint(activeHost.ip, activeHost.port)
                val sock = if (isWs) {
                    CryptoStore.openWebSocketTlsSocket(activeHost.ip, activeHost.port)
                } else {
                    CryptoStore.openPinnedTlsSocket(activeHost.ip, activeHost.port, activeHost.tlsFp)
                }
                activeSocket = sock
                activeIsWs = isWs
                val input = DataInputStream(sock.inputStream)
                val output = DataOutputStream(sock.outputStream)
                activeOut = output

                // 1. Read challenge nonce
                val (_, challengeBytes) = FrameCodec.readFrame(input, isWs)
                val challengeObj = JSONObject(String(challengeBytes, Charsets.UTF_8))
                val nonce = Base64.decode(challengeObj.getString("nonce_b64"), Base64.NO_WRAP)
                activeNonce = nonce
                activeTlsFp = activeHost.tlsFp

                // 2. Sign dual-verification bound payload (nonce + pinned TLS FP + 2FA TOTP + Session Code)
                val cleanTotp = totpCode.trim()
                val cleanSession = sessionCode.trim().uppercase()
                val bound = FrameCodec.buildBoundPayload(
                    "RUST-REMOTE-AUTH-V2|",
                    nonce,
                    host.tlsFp,
                    cleanTotp,
                    cleanSession,
                )
                val sigB64 = store.signBase64(bound)
                val authReq = JSONObject().apply {
                    put("type", "auth")
                    put("device_id", host.deviceId)
                    put("signature_b64", sigB64)
                    put("totp_code", cleanTotp)
                    put("session_code", cleanSession)
                }
                FrameCodec.writeFrame(output, FrameCodec.FRAME_JSON, authReq.toString().toByteArray(Charsets.UTF_8), isWs)

                // 3. Read auth result
                val (_, respBytes) = FrameCodec.readFrame(input, isWs)
                val resp = JSONObject(String(respBytes, Charsets.UTF_8))
                if (resp.optString("type") != "auth_ok") {
                    val msg = resp.optString("message", tr().errorAuthFailed)
                    disconnect()
                    _state.value = RemoteUiState.Error(msg)
                    return@launch
                }

                val w = resp.optInt("width", 1280)
                val h = resp.optInt("height", 720)
                _hostAllowCamera.value = resp.optBoolean("allow_camera", false)
                _hostAllowTalkback.value = resp.optBoolean("allow_talkback", false)
                _audioEnabled.value = false
                _cameraActive.value = false
                _talkbackUnlocked.value = false
                _cameraFrame.value = null
                // 20s dead-socket timeout (server sends 2s heartbeats when screen is static)
                sock.soTimeout = 20000
                _state.value = RemoteUiState.Connected(activeHost, w, h)
                RemoteSessionService.start(appContext, activeHost.host)

                // 4. Stream receive loop
                runReceiveLoop(sock, input, isWs, activeHost, w, h)
            } catch (e: Exception) {
                if (_state.value is RemoteUiState.Connected || _state.value is RemoteUiState.Busy) {
                    _state.value = RemoteUiState.Error(e.message ?: tr().errorDisconnected)
                }
            } finally {
                fileHelper.closeDownload()
                disconnectInternal()
                RemoteSessionService.stop(appContext)
            }
        }
    }

    private suspend fun runReceiveLoop(
        sock: SSLSocket,
        input: DataInputStream,
        isWs: Boolean,
        host: EnrolledHost,
        initW: Int,
        initH: Int,
    ) {
        var backingCanvas: Canvas? = null
        val fullOpts = BitmapFactory.Options().apply {
            inPreferredConfig = Bitmap.Config.RGB_565
            inMutable = true
        }
        val tileOpts = BitmapFactory.Options().apply {
            inPreferredConfig = Bitmap.Config.RGB_565
        }
        while (activeSocket == sock && !sock.isClosed) {
            val (kind, payload) = FrameCodec.readFrame(input, isWs)
            when (kind) {
                FrameCodec.FRAME_JPEG -> {
                    val bmp = BitmapFactory.decodeByteArray(payload, 0, payload.size, fullOpts)
                    if (bmp != null) {
                        synchronized(frameLock) {
                            backingBmp = bmp
                            backingCanvas = Canvas(bmp)
                        }
                        _frameSeq.value = _frameSeq.value + 1L
                    }
                }
                FrameCodec.FRAME_TILE -> if (payload.size > 8) {
                    val tx = ((payload[0].toInt() and 0xFF) shl 8) or (payload[1].toInt() and 0xFF)
                    val ty = ((payload[2].toInt() and 0xFF) shl 8) or (payload[3].toInt() and 0xFF)
                    val tile = BitmapFactory.decodeByteArray(payload, 8, payload.size - 8, tileOpts)
                    if (tile != null) {
                        var drew = false
                        synchronized(frameLock) {
                            val cvs = backingCanvas
                            if (backingBmp != null && cvs != null) {
                                cvs.drawBitmap(tile, tx.toFloat(), ty.toFloat(), null)
                                drew = true
                            }
                        }
                        tile.recycle()
                        if (drew) _frameSeq.value = _frameSeq.value + 1L
                    }
                }
                FrameCodec.FRAME_AUDIO -> if (payload.isNotEmpty() && _audioEnabled.value) {
                    audioController.playAudioChunk(payload)
                }
                FrameCodec.FRAME_CAMERA -> if (payload.isNotEmpty() && _cameraActive.value) {
                    val camBmp = BitmapFactory.decodeByteArray(payload, 0, payload.size, tileOpts)
                    if (camBmp != null) _cameraFrame.value = camBmp
                }
                FrameCodec.FRAME_JSON -> {
                    val shouldBreak = handleIncomingJson(
                        JSONObject(String(payload, Charsets.UTF_8)),
                        host,
                        initW,
                        initH,
                    )
                    if (shouldBreak) break
                }
            }
        }
    }

    private suspend fun handleIncomingJson(
        msg: JSONObject,
        host: EnrolledHost,
        initW: Int,
        initH: Int,
    ): Boolean {
        when (msg.optString("type")) {
            "error" -> {
                _state.value = RemoteUiState.Error(
                    msg.optString("message", tr().errorDisconnectedByHost)
                )
                return true
            }
            "resize" -> {
                val nw = msg.optInt("width", initW)
                val nh = msg.optInt("height", initH)
                if (nw > 0 && nh > 0) {
                    _state.value = RemoteUiState.Connected(host, nw, nh)
                }
            }
            "clipboard_sync" -> {
                val text = msg.optString("text", "")
                if (text.isNotEmpty() && text != lastSyncedClipboard) {
                    lastSyncedClipboard = text
                    withContext(Dispatchers.Main) {
                        clipboardHelper.write(text)
                    }
                    _toastMsg.value = tr().toastClipboardCopiedFromHost
                }
            }
            "file_list_res" -> {
                val path = msg.optString("path", "")
                val parent = if (msg.isNull("parent")) null else msg.optString("parent", "")
                val arr = msg.optJSONArray("entries")
                val list = mutableListOf<RemoteFileEntry>()
                if (arr != null) {
                    for (i in 0 until arr.length()) {
                        val o = arr.getJSONObject(i)
                        list.add(
                            RemoteFileEntry(
                                name = o.optString("name", ""),
                                path = o.optString("path", ""),
                                isDir = o.optBoolean("is_dir", false),
                                size = o.optLong("size", 0L),
                            )
                        )
                    }
                }
                _fileList.value = RemoteFileList(path, parent, list)
            }
            "file_download_start" -> {
                val name = msg.optString("name", "download.bin")
                fileHelper.beginDownload(name)
                _toastMsg.value = tr().toastDownloadingFile(name)
            }
            "file_download_chunk" -> {
                val b64 = msg.optString("data_b64", "")
                if (b64.isNotEmpty()) {
                    fileHelper.writeDownloadChunk(Base64.decode(b64, Base64.DEFAULT))
                }
            }
            "file_download_end" -> {
                fileHelper.closeDownload()
                if (msg.optBoolean("ok", false)) {
                    _toastMsg.value = tr().toastDownloadedTo(fileHelper.downloadName)
                } else {
                    _toastMsg.value = msg.optString("error", tr().toastDownloadFailed)
                }
            }
            "media_state" -> {
                val aud = msg.optBoolean("audio", _audioEnabled.value)
                val cam = msg.optBoolean("camera", _cameraActive.value)
                val tb = msg.optBoolean("talkback", _talkbackUnlocked.value)
                _audioEnabled.value = aud
                if (!aud) audioController.releaseAudioTrack()
                _cameraActive.value = cam
                if (!cam) _cameraFrame.value = null
                _talkbackUnlocked.value = tb
                if (!tb) audioController.stopPtt()
            }
            "media_error" -> {
                _toastMsg.value = msg.optString("message", tr().toastMediaDenied)
            }
            "file_upload_ack" -> {
                if (msg.optBoolean("ok", false)) {
                    _toastMsg.value = tr().toastUploadSuccess(msg.optString("saved_path", ""))
                } else {
                    _toastMsg.value = msg.optString("error", tr().toastUploadFailed)
                }
            }
        }
        return false
    }

    fun sendPointer(mask: Int, x: Int, y: Int) {
        if (activeOut == null) return
        val cx = x.coerceIn(0, 65535)
        val cy = y.coerceIn(0, 65535)
        val pkt = byteArrayOf(
            (mask and 0xFF).toByte(),
            ((cx ushr 8) and 0xFF).toByte(),
            (cx and 0xFF).toByte(),
            ((cy ushr 8) and 0xFF).toByte(),
            (cy and 0xFF).toByte(),
        )
        if (mask == 0) {
            pendingMove.set(pkt)
        } else {
            pendingMove.set(null)
            controlChannel.trySend(FrameCodec.FRAME_PTR to pkt)
        }
        writeWake.trySend(Unit)
    }

    fun sendText(text: String) {
        if (text.isEmpty()) return
        sendControlJson(
            JSONObject().apply {
                put("type", "text")
                put("value", text.take(512))
            }
        )
    }

    fun sendShortcut(name: String) {
        sendControlJson(
            JSONObject().apply {
                put("type", "shortcut")
                put("name", name)
            }
        )
    }

    fun setAudioEnabled(enabled: Boolean) {
        _audioEnabled.value = enabled
        if (!enabled) audioController.releaseAudioTrack()
        sendControlJson(
            JSONObject().apply {
                put("type", "audio_toggle")
                put("enabled", enabled)
            }
        )
    }

    fun requestStepUp(feature: String, totpCode: String) {
        val nonce = activeNonce ?: return
        val cleanTotp = totpCode.trim()
        val feat = feature.trim().lowercase()
        val bound = FrameCodec.buildBoundPayload(
            "RUST-REMOTE-STEPUP-V1|",
            nonce,
            activeTlsFp,
            feat,
            cleanTotp,
        )
        val sigB64 = store.signBase64(bound)
        sendControlJson(
            JSONObject().apply {
                put("type", "step_up_auth")
                put("feature", feat)
                put("totp_code", cleanTotp)
                put("signature_b64", sigB64)
            }
        )
    }

    fun stopCamera() {
        _cameraActive.value = false
        _cameraFrame.value = null
        sendControlJson(JSONObject().apply { put("type", "camera_stop") })
    }

    fun stopTalkback() {
        audioController.stopPtt()
        _talkbackUnlocked.value = false
        sendControlJson(JSONObject().apply { put("type", "talkback_stop") })
    }

    fun startPtt() {
        audioController.startPtt { _talkbackUnlocked.value && activeOut != null }
    }

    fun stopPtt() {
        audioController.stopPtt()
    }

    fun sendStreamConfig(scale: Float, quality: Int, fps: Int) {
        sendControlJson(
            JSONObject().apply {
                put("type", "stream_config")
                put("scale", scale.toDouble())
                put("quality", quality)
                put("fps", fps)
            }
        )
    }

    fun pushAndroidClipboardToHost(andPaste: Boolean = false) {
        val text = clipboardHelper.read() ?: return
        if (text.isEmpty()) return
        lastSyncedClipboard = text
        sendControlJson(
            JSONObject().apply {
                put("type", "clipboard_set")
                put("text", text.take(32768))
            }
        )
        if (andPaste) {
            sendShortcut("ctrl_v")
            _toastMsg.value = tr().toastClipboardPastedToHost
        }
    }

    fun syncAndroidClipboardIfChanged() {
        if (_state.value !is RemoteUiState.Connected) return
        val text = clipboardHelper.read() ?: return
        if (text.isNotEmpty() && text != lastSyncedClipboard) {
            lastSyncedClipboard = text
            sendControlJson(
                JSONObject().apply {
                    put("type", "clipboard_set")
                    put("text", text.take(32768))
                }
            )
        }
    }

    fun pullHostClipboard(copyFirst: Boolean = false) {
        if (copyFirst) sendShortcut("ctrl_c")
        sendControlJson(JSONObject().apply { put("type", "clipboard_get") })
    }

    fun listRemoteFiles(path: String? = null) {
        sendControlJson(
            JSONObject().apply {
                put("type", "file_list")
                if (!path.isNullOrBlank()) put("path", path)
            }
        )
    }

    fun downloadRemoteFile(path: String) {
        sendControlJson(
            JSONObject().apply {
                put("type", "file_download_req")
                put("path", path)
            }
        )
    }

    fun uploadLocalFile(uri: Uri) {
        val out = activeOut ?: return
        scope.launch {
            try {
                val (fileName, fileSize) = fileHelper.queryUriMeta(uri)
                if (fileSize > 50L * 1024L * 1024L) {
                    _toastMsg.value = tr().toastFileTooLarge
                    return@launch
                }
                val transferId = UUID.randomUUID().toString().take(12)
                _toastMsg.value = tr().toastUploadingFile(fileName)

                writeSyncJson(
                    out,
                    JSONObject().apply {
                        put("type", "file_upload_start")
                        put("transfer_id", transferId)
                        put("name", fileName)
                        put("size", fileSize)
                    },
                )

                appContext.contentResolver.openInputStream(uri)?.use { stream ->
                    val buf = ByteArray(24 * 1024)
                    while (true) {
                        val n = stream.read(buf)
                        if (n <= 0) break
                        val b64 = Base64.encodeToString(buf, 0, n, Base64.NO_WRAP)
                        writeSyncJson(
                            out,
                            JSONObject().apply {
                                put("type", "file_upload_chunk")
                                put("transfer_id", transferId)
                                put("data_b64", b64)
                            },
                        )
                    }
                } ?: throw IllegalStateException(tr().errorCannotOpenLocalFile)

                writeSyncJson(
                    out,
                    JSONObject().apply {
                        put("type", "file_upload_end")
                        put("transfer_id", transferId)
                    },
                )
            } catch (e: Exception) {
                _toastMsg.value = tr().toastUploadError(e.message ?: "error")
            }
        }
    }

    private fun writeSyncJson(out: DataOutputStream, obj: JSONObject) {
        synchronized(writeLock) {
            FrameCodec.writeFrame(out, FrameCodec.FRAME_JSON, obj.toString().toByteArray(Charsets.UTF_8), activeIsWs)
        }
    }

    private fun sendControlJson(obj: JSONObject) {
        if (activeOut == null) return
        controlChannel.trySend(FrameCodec.FRAME_JSON to obj.toString().toByteArray(Charsets.UTF_8))
        writeWake.trySend(Unit)
    }

    fun disconnect() {
        audioController.releaseAll()
        _audioEnabled.value = false
        _cameraActive.value = false
        _talkbackUnlocked.value = false
        _cameraFrame.value = null
        activeNonce = null
        pendingMove.set(null)
        disconnectInternal()
        RemoteSessionService.stop(appContext)
        _state.value = RemoteUiState.Idle
        synchronized(frameLock) {
            backingBmp = null
        }
        _frameSeq.value = _frameSeq.value + 1L
        _fileList.value = null
    }

    private fun disconnectInternal() {
        activeOut = null
        val sock = activeSocket
        activeSocket = null
        try {
            sock?.close()
        } catch (_: Exception) {
        }
    }
}
