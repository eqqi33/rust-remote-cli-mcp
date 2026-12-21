package com.rustremote.desktop

import android.Manifest
import android.app.Activity
import android.content.pm.ActivityInfo
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.graphics.Paint
import android.graphics.RectF
import android.media.AudioAttributes
import android.media.SoundPool
import android.os.Build
import android.os.Bundle
import android.view.WindowManager
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.calculateCentroid
import androidx.compose.foundation.gestures.calculatePan
import androidx.compose.foundation.gestures.calculateZoom
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.core.content.ContextCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import com.rustremote.desktop.domain.model.QualityPresets
import com.rustremote.desktop.domain.model.RemoteUiState
import com.rustremote.desktop.ui.components.CameraLiveDialog
import com.rustremote.desktop.ui.components.FileTransferDialog
import com.rustremote.desktop.ui.components.IconKey
import com.rustremote.desktop.ui.components.StepUpAuthDialog
import com.rustremote.desktop.ui.components.StreamQualityDialog
import com.rustremote.desktop.ui.i18n.AppLanguage
import com.rustremote.desktop.ui.i18n.LocalStrings
import com.rustremote.desktop.ui.screens.EnrollScreen
import com.rustremote.desktop.ui.screens.HomeDevicesScreen
import com.rustremote.desktop.ui.theme.AccentGreen
import com.rustremote.desktop.ui.theme.AccentRed
import com.rustremote.desktop.ui.theme.AccentSky
import com.rustremote.desktop.ui.theme.AppColors
import com.rustremote.desktop.ui.theme.BgDark
import com.rustremote.desktop.ui.theme.BorderDark
import com.rustremote.desktop.ui.theme.CardDark
import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.cos
import kotlin.math.hypot

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // Block screenshots, screen recording, and Recents thumbnail leaks of remote screen & 2FA
        window.setFlags(
            WindowManager.LayoutParams.FLAG_SECURE,
            WindowManager.LayoutParams.FLAG_SECURE,
        )
        enableEdgeToEdge(
            statusBarStyle = SystemBarStyle.dark(android.graphics.Color.TRANSPARENT),
            navigationBarStyle = SystemBarStyle.dark(android.graphics.Color.TRANSPARENT),
        )
        val store = RemoteSessionHolder.store(applicationContext)
        val client = RemoteSessionHolder.client(applicationContext)

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            if (ContextCompat.checkSelfPermission(
                    this,
                    Manifest.permission.POST_NOTIFICATIONS,
                ) != PackageManager.PERMISSION_GRANTED
            ) {
                requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), 1001)
            }
        }

        setContent {
            MaterialTheme(colorScheme = AppColors) {
                Surface(modifier = Modifier.fillMaxSize(), color = BgDark) {
                    RustRemoteApp(store, client)
                }
            }
        }
    }

    override fun onResume() {
        super.onResume()
        // Seamless clipboard: push Android clipboard to laptop automatically when returning from another app
        RemoteSessionHolder.client(applicationContext).syncAndroidClipboardIfChanged()
    }
}

@Composable
fun RustRemoteApp(store: CryptoStore, client: RemoteDesktopClient) {
    val uiState by client.state.collectAsState()
    var showEnroll by rememberSaveable { mutableStateOf(false) }
    var hostsVersion by remember { mutableIntStateOf(0) }
    var language by remember { mutableStateOf(AppLanguage.fromCode(store.getLanguageCode())) }
    val hosts = remember(hostsVersion, uiState) { store.listEnrolledHosts() }

    CompositionLocalProvider(LocalStrings provides language.strings()) {
        when (val s = uiState) {
            is RemoteUiState.Connected -> {
                LiveDesktopScreen(
                    connected = s,
                    client = client,
                    onDisconnect = { client.disconnect() },
                )
            }
            else -> {
                if (showEnroll) {
                    EnrollScreen(
                        uiState = s,
                        onBack = {
                            client.clearMessage()
                            showEnroll = false
                        },
                        onEnroll = { payload, totp ->
                            client.enroll(payload, totp) {
                                hostsVersion++
                                showEnroll = false
                            }
                        },
                    )
                } else {
                    HomeDevicesScreen(
                        store = store,
                        hosts = hosts,
                        uiState = s,
                        language = language,
                        onChangeLanguage = { next ->
                            language = next
                            store.setLanguageCode(next.code)
                        },
                        onAddDevice = {
                            client.clearMessage()
                            showEnroll = true
                        },
                        onConnect = { host, totp, sessionCode ->
                            client.connect(host, totp, sessionCode)
                        },
                        onUpdateEndpoint = { host, newIp, newPort ->
                            store.saveEnrolledHost(host.copy(ip = newIp, port = newPort))
                            hostsVersion++
                        },
                        onRemove = { host ->
                            store.removeEnrolledHost(host)
                            hostsVersion++
                        },
                    )
                }
            }
        }
    }
}

@Composable
fun LiveDesktopScreen(
    connected: RemoteUiState.Connected,
    client: RemoteDesktopClient,
    onDisconnect: () -> Unit,
) {
    val s = LocalStrings.current
    val context = LocalContext.current
    val view = LocalView.current
    val haptic = LocalHapticFeedback.current
    val isLandscape = LocalConfiguration.current.orientation == Configuration.ORIENTATION_LANDSCAPE
    var isMaximized by rememberSaveable { mutableStateOf(false) }
    val fullscreenMode = isLandscape || isMaximized

    val scrollSoundPool = remember {
        val attrs = AudioAttributes.Builder()
            .setUsage(AudioAttributes.USAGE_ASSISTANCE_SONIFICATION)
            .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
            .build()
        SoundPool.Builder()
            .setMaxStreams(4)
            .setAudioAttributes(attrs)
            .build()
    }
    val scrollTickSoundId = remember {
        scrollSoundPool.load(context, R.raw.scroll_tick, 1)
    }
    DisposableEffect(Unit) {
        onDispose { scrollSoundPool.release() }
    }
    fun playScrollTick(up: Boolean) {
        val rate = if (up) 1.08f else 0.96f
        scrollSoundPool.play(scrollTickSoundId, 0.72f, 0.72f, 1, 0, rate)
        haptic.performHapticFeedback(HapticFeedbackType.TextHandleMove)
    }

    DisposableEffect(view) {
        view.keepScreenOn = true
        onDispose { view.keepScreenOn = false }
    }
    DisposableEffect(isMaximized) {
        val activity = context as? Activity
        activity?.requestedOrientation = if (isMaximized) {
            ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
        } else {
            ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
        }
        onDispose {
            activity?.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
        }
    }
    DisposableEffect(fullscreenMode) {
        val window = (context as? Activity)?.window
        val controller = window?.let { WindowCompat.getInsetsController(it, view) }
        if (fullscreenMode) {
            controller?.systemBarsBehavior =
                WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
            controller?.hide(WindowInsetsCompat.Type.systemBars())
        } else {
            controller?.show(WindowInsetsCompat.Type.systemBars())
        }
        onDispose { controller?.show(WindowInsetsCompat.Type.systemBars()) }
    }

    val frameSeq by client.frameSeq.collectAsState()
    val toastMsg by client.toastMsg.collectAsState()
    val remoteFiles by client.fileList.collectAsState()
    val audioEnabled by client.audioEnabled.collectAsState()
    val cameraActive by client.cameraActive.collectAsState()
    val talkbackUnlocked by client.talkbackUnlocked.collectAsState()
    val pttTransmitting by client.pttTransmitting.collectAsState()
    val cameraFrame by client.cameraFrame.collectAsState()
    val hostAllowCamera by client.hostAllowCamera.collectAsState()
    val hostAllowTalkback by client.hostAllowTalkback.collectAsState()

    var stepUpFeature by rememberSaveable { mutableStateOf<String?>(null) }
    var stepUpTotp by remember { mutableStateOf("") }
    var pendingPermFallback by rememberSaveable { mutableStateOf<String?>(null) }

    val micPermLauncher = rememberLauncherForActivityResult(
        contract = ActivityResultContracts.RequestPermission()
    ) { granted ->
        val fallback = pendingPermFallback
        pendingPermFallback = null
        if (granted) {
            stepUpTotp = ""
            stepUpFeature = if (hostAllowCamera && hostAllowTalkback) "media" else "talkback"
        } else if (fallback == "camera") {
            Toast.makeText(context, s.micPermissionDeniedCameraOnly, Toast.LENGTH_SHORT).show()
            stepUpTotp = ""
            stepUpFeature = "camera"
        } else {
            Toast.makeText(context, s.micPermissionDenied, Toast.LENGTH_SHORT).show()
        }
    }

    fun triggerMediaStepUp(primary: String) {
        val wantCombined = hostAllowCamera && hostAllowTalkback && (!cameraActive || !talkbackUnlocked)
        val needMicPerm = primary == "talkback" || wantCombined
        if (needMicPerm && ContextCompat.checkSelfPermission(context, Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) {
            pendingPermFallback = if (primary == "camera") "camera" else null
            micPermLauncher.launch(Manifest.permission.RECORD_AUDIO)
            return
        }
        stepUpTotp = ""
        stepUpFeature = if (wantCombined) "media" else primary
    }

    var viewSize by remember { mutableStateOf(IntSize(1, 1)) }
    val liveSentinel = "\u200B"
    var liveInput by remember { mutableStateOf(TextFieldValue(liveSentinel, TextRange(1))) }
    var dragHoldMode by rememberSaveable { mutableStateOf(false) }
    var showFileDialog by rememberSaveable { mutableStateOf(false) }
    var showQualityDialog by rememberSaveable { mutableStateOf(false) }
    var showOverlay by rememberSaveable { mutableStateOf(false) }
    var qualityIdx by rememberSaveable { mutableIntStateOf(1) }
    var lastX by remember { mutableIntStateOf(connected.screenWidth / 2) }
    var lastY by remember { mutableIntStateOf(connected.screenHeight / 2) }
    var cursorShown by remember { mutableStateOf(false) }
    var zoomScale by remember { mutableFloatStateOf(1f) }
    var panX by remember { mutableFloatStateOf(0f) }
    var panY by remember { mutableFloatStateOf(0f) }
    val bitmapPaint = remember { Paint(Paint.FILTER_BITMAP_FLAG) }
    val dstRect = remember { RectF() }

    LaunchedEffect(toastMsg) {
        val m = toastMsg
        if (m != null) {
            Toast.makeText(context, m, Toast.LENGTH_SHORT).show()
            client.clearToast()
        }
    }
    LaunchedEffect(Unit) {
        val p = QualityPresets[qualityIdx]
        client.sendStreamConfig(p.scale, p.quality, p.fps)
    }

    val fileUploadPicker = rememberLauncherForActivityResult(
        contract = ActivityResultContracts.OpenDocument()
    ) { uri ->
        if (uri != null) {
            client.uploadLocalFile(uri)
        }
    }

    fun baseRect(): FloatArray {
        val boxW = viewSize.width.coerceAtLeast(1).toFloat()
        val boxH = viewSize.height.coerceAtLeast(1).toFloat()
        val srcW = connected.screenWidth.coerceAtLeast(1).toFloat()
        val srcH = connected.screenHeight.coerceAtLeast(1).toFloat()
        val scale = minOf(boxW / srcW, boxH / srcH)
        val drawnW = srcW * scale
        val drawnH = srcH * scale
        return floatArrayOf((boxW - drawnW) / 2f, (boxH - drawnH) / 2f, drawnW, drawnH)
    }

    fun clampPan(nx: Float, ny: Float, z: Float): Pair<Float, Float> {
        if (z <= 1.005f) return 0f to 0f
        val r = baseRect()
        val boxW = viewSize.width.coerceAtLeast(1).toFloat()
        val boxH = viewSize.height.coerceAtLeast(1).toFloat()
        val maxX = ((r[2] * z - boxW) / 2f).coerceAtLeast(0f)
        val maxY = ((r[3] * z - boxH) / 2f).coerceAtLeast(0f)
        return nx.coerceIn(-maxX, maxX) to ny.coerceIn(-maxY, maxY)
    }

    fun drawnRect(): FloatArray {
        val r = baseRect()
        val boxW = viewSize.width.coerceAtLeast(1).toFloat()
        val boxH = viewSize.height.coerceAtLeast(1).toFloat()
        val zW = r[2] * zoomScale
        val zH = r[3] * zoomScale
        val left = (boxW - zW) / 2f + panX
        val top = (boxH - zH) / 2f + panY
        return floatArrayOf(left, top, zW, zH)
    }

    fun resetZoom() {
        zoomScale = 1f
        panX = 0f
        panY = 0f
    }

    fun mapCoords(px: Float, py: Float): Pair<Int, Int> {
        val r = drawnRect()
        val normX = ((px - r[0]) / r[2].coerceAtLeast(1f)).coerceIn(0f, 1f)
        val normY = ((py - r[1]) / r[3].coerceAtLeast(1f)).coerceIn(0f, 1f)
        val x = (normX * (connected.screenWidth - 1)).toInt()
        val y = (normY * (connected.screenHeight - 1)).toInt()
        lastX = x
        lastY = y
        cursorShown = true
        return x to y
    }

    fun clickAt(mask: Int) {
        client.sendPointer(mask, lastX, lastY)
        client.sendPointer(0, lastX, lastY)
    }

    val screenGestures = Modifier.pointerInput(connected, dragHoldMode) {
        val slop = viewConfiguration.touchSlop
        awaitEachGesture {
            val down = awaitFirstDown(requireUnconsumed = false)
            val startPos = down.position
            var moved = false
            var multiTouch = false
            var lastSentAt = 0L
            val moveMask = if (dragHoldMode) 1 else 0
            down.consume()

            while (true) {
                val event = awaitPointerEvent()
                val pressedCount = event.changes.count { it.pressed }
                if (pressedCount >= 2) {
                    multiTouch = true
                    val zoomDelta = event.calculateZoom()
                    val panDelta = event.calculatePan()
                    val centroid = event.calculateCentroid(useCurrent = false)
                    val oldZoom = zoomScale
                    val newZoom = (oldZoom * zoomDelta).coerceIn(1f, 4f)
                    val ratio = newZoom / oldZoom
                    val cx = viewSize.width / 2f
                    val cy = viewSize.height / 2f
                    val (clampedX, clampedY) = clampPan(
                        panX * ratio + (centroid.x - cx) * (1f - ratio) + panDelta.x,
                        panY * ratio + (centroid.y - cy) * (1f - ratio) + panDelta.y,
                        newZoom,
                    )
                    zoomScale = newZoom
                    panX = clampedX
                    panY = clampedY
                    event.changes.forEach { it.consume() }
                    continue
                }
                if (multiTouch) {
                    event.changes.forEach { it.consume() }
                    if (pressedCount == 0) break
                    continue
                }
                val change = event.changes.firstOrNull { it.id == down.id } ?: break
                if (!change.pressed) {
                    change.consume()
                    if (dragHoldMode) {
                        client.sendPointer(0, lastX, lastY)
                    } else if (!moved) {
                        val (cx, cy) = mapCoords(startPos.x, startPos.y)
                        lastX = cx
                        lastY = cy
                        clickAt(1)
                    } else {
                        client.sendPointer(0, lastX, lastY)
                    }
                    break
                }
                val pos = change.position
                if (!moved && hypot(pos.x - startPos.x, pos.y - startPos.y) > slop) {
                    moved = true
                    val (sx, sy) = mapCoords(pos.x, pos.y)
                    client.sendPointer(moveMask, sx, sy)
                    lastSentAt = System.currentTimeMillis()
                } else if (moved) {
                    val now = System.currentTimeMillis()
                    if (now - lastSentAt >= 12L) {
                        lastSentAt = now
                        val (nx, ny) = mapCoords(pos.x, pos.y)
                        client.sendPointer(moveMask, nx, ny)
                    }
                }
                change.consume()
            }
        }
    }

    val trackpadGestures = Modifier.pointerInput(connected, dragHoldMode) {
        val slop = viewConfiguration.touchSlop
        awaitEachGesture {
            val down = awaitFirstDown(requireUnconsumed = false)
            val start = down.position
            var prev = start
            var moved = false
            var twoFinger = false
            var scrollAcc = 0f
            var lastSentAt = 0L
            var accX = lastX.toFloat()
            var accY = lastY.toFloat()
            val maxX = (connected.screenWidth - 1).coerceAtLeast(1).toFloat()
            val maxY = (connected.screenHeight - 1).coerceAtLeast(1).toFloat()
            val sens = 1.6f *
                (connected.screenWidth.toFloat() / size.width.coerceAtLeast(1)).coerceAtLeast(0.6f)
            val mask = if (dragHoldMode) 1 else 0
            cursorShown = true
            if (dragHoldMode) client.sendPointer(1, lastX, lastY)
            down.consume()

            while (true) {
                val event = awaitPointerEvent()
                if (event.changes.count { it.pressed } >= 2) twoFinger = true
                val change = event.changes.firstOrNull { it.id == down.id } ?: break
                if (!change.pressed) {
                    if (dragHoldMode) {
                        client.sendPointer(0, lastX, lastY)
                    } else if (!moved && !twoFinger) {
                        clickAt(1)
                    } else if (!twoFinger) {
                        client.sendPointer(0, lastX, lastY)
                    }
                    event.changes.forEach { it.consume() }
                    break
                }
                val pos = change.position
                val dx = pos.x - prev.x
                val dy = pos.y - prev.y
                prev = pos
                if (!moved && hypot(pos.x - start.x, pos.y - start.y) > slop) moved = true
                if (moved) {
                    if (twoFinger) {
                        scrollAcc += dy
                        if (abs(scrollAcc) >= 36f) {
                            clickAt(if (scrollAcc < 0f) 16 else 8)
                            scrollAcc = 0f
                        }
                    } else {
                        accX = (accX + dx * sens).coerceIn(0f, maxX)
                        accY = (accY + dy * sens).coerceIn(0f, maxY)
                        lastX = accX.toInt()
                        lastY = accY.toInt()
                        val now = System.currentTimeMillis()
                        if (now - lastSentAt >= 12L) {
                            lastSentAt = now
                            client.sendPointer(mask, lastX, lastY)
                        }
                    }
                }
                event.changes.forEach { it.consume() }
            }
        }
    }

    @Composable
    fun ScreenView(modifier: Modifier, showInlineZoomBadge: Boolean = false) {
        Box(
            modifier = modifier
                .background(Color.Black)
                .clipToBounds()
                .onSizeChanged {
                    viewSize = it
                    val (cx, cy) = clampPan(panX, panY, zoomScale)
                    panX = cx
                    panY = cy
                }
                .then(screenGestures),
            contentAlignment = Alignment.Center,
        ) {
            val hasFrame = frameSeq > 0L && client.backingBmp != null
            if (hasFrame) {
                Canvas(modifier = Modifier.fillMaxSize()) {
                    // Read frameSeq inside draw scope so Compose redraws zero-copy on every delta tile
                    @Suppress("UNUSED_VARIABLE")
                    val tick = frameSeq
                    val r = drawnRect()
                    dstRect.set(r[0], r[1], r[0] + r[2], r[1] + r[3])
                    drawIntoCanvas { canvas ->
                        synchronized(client.frameLock) {
                            val currentBmp = client.backingBmp
                            if (currentBmp != null && !currentBmp.isRecycled) {
                                canvas.nativeCanvas.drawBitmap(currentBmp, null, dstRect, bitmapPaint)
                            }
                        }
                    }
                    if (cursorShown) {
                        val c = Offset(
                            r[0] + lastX / (connected.screenWidth - 1).coerceAtLeast(1).toFloat() * r[2],
                            r[1] + lastY / (connected.screenHeight - 1).coerceAtLeast(1).toFloat() * r[3],
                        )
                        drawCircle(
                            color = if (dragHoldMode) AccentGreen else AccentSky,
                            radius = 12f,
                            center = c,
                            style = Stroke(width = 3f),
                        )
                        drawCircle(color = Color.White, radius = 3f, center = c)
                    }
                }
            } else {
                Text(s.waitingScreenFrame, color = Color(0xFF94A3B8))
            }

            if (showInlineZoomBadge && zoomScale > 1.02f) {
                IconKey(
                    icon = LucideIcons.RotateCcw,
                    contentDescription = s.resetZoomDesc,
                    tint = AccentSky,
                    container = CardDark.copy(alpha = 0.88f),
                    modifier = Modifier.align(Alignment.TopEnd).padding(6.dp),
                    onClick = { resetZoom() },
                )
            }
        }
    }

    @Composable
    fun ScrollWheelStrip(modifier: Modifier) {
        var wheelOffset by remember { mutableFloatStateOf(0f) }
        var isScrolling by remember { mutableStateOf(false) }
        var lastDir by remember { mutableIntStateOf(0) } // -1 = up, 1 = down, 0 = idle

        Box(
            modifier = modifier
                .clip(RoundedCornerShape(16.dp))
                .background(if (isScrolling) Color(0xFF0F1D32) else Color(0xFF0B1320))
                .border(
                    width = if (isScrolling) 1.5.dp else 1.dp,
                    color = if (isScrolling) AccentSky else BorderDark,
                    shape = RoundedCornerShape(16.dp),
                )
                .pointerInput(connected) {
                    awaitEachGesture {
                        val down = awaitFirstDown(requireUnconsumed = false)
                        isScrolling = true
                        var prevY = down.position.y
                        var acc = 0f
                        var moved = false
                        down.consume()

                        while (true) {
                            val event = awaitPointerEvent()
                            val change = event.changes.firstOrNull { it.id == down.id } ?: break
                            if (!change.pressed) {
                                if (!moved) {
                                    val tapUp = down.position.y < size.height / 2f
                                    wheelOffset += if (tapUp) -24f else 24f
                                    lastDir = if (tapUp) -1 else 1
                                    clickAt(if (tapUp) 8 else 16)
                                    playScrollTick(tapUp)
                                }
                                change.consume()
                                break
                            }
                            val dy = change.position.y - prevY
                            prevY = change.position.y
                            if (abs(dy) > 0.5f) {
                                moved = true
                                wheelOffset += dy
                                acc += dy
                                val step = 24f
                                while (abs(acc) >= step) {
                                    val up = acc < 0f
                                    lastDir = if (up) -1 else 1
                                    clickAt(if (up) 8 else 16)
                                    playScrollTick(up)
                                    acc += if (up) step else -step
                                }
                            }
                            change.consume()
                        }
                        isScrolling = false
                    }
                },
            contentAlignment = Alignment.Center,
        ) {
            // Animated 3D cylindrical mouse-wheel ridges
            Canvas(modifier = Modifier.fillMaxSize().padding(vertical = 26.dp)) {
                val w = size.width
                val h = size.height
                if (h <= 4f) return@Canvas
                val spacing = 22f
                val phase = ((wheelOffset % spacing) + spacing) % spacing
                val halfH = (h / 2f).coerceAtLeast(1f)
                var y = phase - spacing
                while (y <= h + spacing) {
                    if (y in 0f..h) {
                        val norm = ((y - halfH) / halfH).coerceIn(-1f, 1f)
                        val curve = cos(norm * (PI.toFloat() / 2f)).coerceIn(0f, 1f)
                        val alpha = (0.14f + 0.72f * curve).coerceIn(0f, 1f)
                        val lineW = w * (0.34f + 0.36f * curve)
                        val strokeW = 2.2f + 2.4f * curve
                        val ridgeColor = if (isScrolling) AccentSky.copy(alpha = alpha) else Color(0xFF94A3B8).copy(alpha = alpha)
                        drawLine(
                            color = ridgeColor,
                            start = Offset((w - lineW) / 2f, y),
                            end = Offset((w + lineW) / 2f, y),
                            strokeWidth = strokeW,
                            cap = StrokeCap.Round,
                        )
                    }
                    y += spacing
                }
            }
            Icon(
                imageVector = LucideIcons.ChevronUp,
                contentDescription = s.scrollUpDesc,
                tint = if (isScrolling && lastDir == -1) AccentSky else Color(0xFF64748B),
                modifier = Modifier.align(Alignment.TopCenter).padding(top = 6.dp).size(16.dp),
            )
            Icon(
                imageVector = LucideIcons.ChevronDown,
                contentDescription = s.scrollDownDesc,
                tint = if (isScrolling && lastDir == 1) AccentSky else Color(0xFF64748B),
                modifier = Modifier.align(Alignment.BottomCenter).padding(bottom = 6.dp).size(16.dp),
            )
        }
    }

    @Composable
    fun TrackpadPanel(modifier: Modifier) {
        Column(modifier = modifier, verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Row(
                modifier = Modifier.weight(1f).fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                Box(
                    modifier = Modifier
                        .weight(1f)
                        .fillMaxHeight()
                        .clip(RoundedCornerShape(14.dp))
                        .background(Color(0xFF111827))
                        .border(1.dp, BorderDark, RoundedCornerShape(14.dp))
                        .then(trackpadGestures),
                    contentAlignment = Alignment.Center,
                ) {
                    Text(
                        s.trackpadGestureHint,
                        color = Color(0xFF64748B),
                        fontSize = 11.sp,
                        textAlign = TextAlign.Center,
                        modifier = Modifier.padding(12.dp),
                    )
                }
                ScrollWheelStrip(
                    modifier = Modifier
                        .width(54.dp)
                        .fillMaxHeight(),
                )
            }
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                Button(
                    onClick = { clickAt(1) },
                    modifier = Modifier.weight(1f).height(42.dp),
                    colors = ButtonDefaults.buttonColors(containerColor = Color(0xFF1E293B), contentColor = Color.White),
                    shape = RoundedCornerShape(10.dp),
                ) { Text(s.leftClickButton, fontSize = 12.sp) }
                Button(
                    onClick = { clickAt(4) },
                    modifier = Modifier.weight(1f).height(42.dp),
                    colors = ButtonDefaults.buttonColors(containerColor = Color(0xFF1E293B), contentColor = Color.White),
                    shape = RoundedCornerShape(10.dp),
                ) { Text(s.rightClickButton, fontSize = 12.sp) }
            }
        }
    }

    @Composable
    fun TalkbackPttBar() {
        if (!talkbackUnlocked) return
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .clip(RoundedCornerShape(10.dp))
                .background(if (pttTransmitting) Color(0xFF0F291E) else Color(0xFF1E293B))
                .border(
                    1.dp,
                    if (pttTransmitting) AccentGreen else AccentSky,
                    RoundedCornerShape(10.dp),
                )
                .padding(horizontal = 8.dp, vertical = 6.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Box(
                modifier = Modifier
                    .weight(1f)
                    .height(38.dp)
                    .clip(RoundedCornerShape(8.dp))
                    .background(if (pttTransmitting) AccentGreen else Color(0xFF0F172A))
                    .pointerInput(talkbackUnlocked) {
                        awaitEachGesture {
                            val down = awaitFirstDown(requireUnconsumed = false)
                            client.startPtt()
                            down.consume()
                            while (true) {
                                val ev = awaitPointerEvent()
                                val ch = ev.changes.firstOrNull { it.id == down.id } ?: break
                                ch.consume()
                                if (!ch.pressed) break
                            }
                            client.stopPtt()
                        }
                    },
                contentAlignment = Alignment.Center,
            ) {
                Text(
                    if (pttTransmitting) s.pttTransmittingLabel else s.pttHoldToTalkLabel,
                    color = if (pttTransmitting) Color(0xFF052E16) else Color.White,
                    fontSize = 12.sp,
                    fontWeight = FontWeight.Bold,
                )
            }
            IconKey(
                icon = LucideIcons.X,
                contentDescription = s.stopTalkbackDesc,
                tint = AccentRed,
                container = Color(0xFF0F172A),
                onClick = { client.stopTalkback() },
            )
        }
    }

    @Composable
    fun ToolbarKeys() {
        Row(
            modifier = Modifier.horizontalScroll(rememberScrollState()),
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            IconKey(
                icon = if (audioEnabled) LucideIcons.Volume2 else LucideIcons.VolumeX,
                contentDescription = if (audioEnabled) s.muteAudioDesc else s.enableAudioDesc,
                highlight = audioEnabled,
            ) { client.setAudioEnabled(!audioEnabled) }
            IconKey(
                icon = LucideIcons.Camera,
                contentDescription = s.cameraAndMicDesc,
                highlight = cameraActive,
            ) {
                if (cameraActive) {
                    client.stopCamera()
                } else {
                    triggerMediaStepUp("camera")
                }
            }
            IconKey(
                icon = LucideIcons.Mic,
                contentDescription = s.talkbackDesc,
                highlight = talkbackUnlocked,
            ) {
                if (talkbackUnlocked) {
                    client.stopTalkback()
                } else {
                    triggerMediaStepUp("talkback")
                }
            }
            IconKey(LucideIcons.SlidersHorizontal, s.qualityTitle) { showQualityDialog = true }
            IconKey(
                icon = LucideIcons.Hand,
                contentDescription = s.dragModeDesc,
                highlight = dragHoldMode,
            ) { dragHoldMode = !dragHoldMode }
            IconKey(LucideIcons.ClipboardPaste, s.toastClipboardPastedToHost) { client.pushAndroidClipboardToHost(andPaste = true) }
            IconKey(LucideIcons.ClipboardCopy, s.toastClipboardCopiedFromHost) { client.pullHostClipboard(copyFirst = true) }
            IconKey(LucideIcons.FolderUp, s.fileTransferTitle) {
                client.listRemoteFiles(null)
                showFileDialog = true
            }
            IconKey(LucideIcons.ChevronUp, s.scrollUpDesc) { clickAt(8) }
            IconKey(LucideIcons.ChevronDown, s.scrollDownDesc) { clickAt(16) }
            IconKey(LucideIcons.X, "Esc") { client.sendShortcut("esc") }
            IconKey(LucideIcons.CornerDownLeft, "Enter") { client.sendShortcut("enter") }
            IconKey(LucideIcons.Delete, "Backspace") { client.sendShortcut("backspace") }
            IconKey(LucideIcons.Layers, "Alt+Tab") { client.sendShortcut("alt_tab") }
            IconKey(LucideIcons.Monitor, "Win+D") { client.sendShortcut("win_d") }
            IconKey(LucideIcons.Activity, "Task Manager") { client.sendShortcut("ctrl_shift_esc") }
        }
    }

    @Composable
    fun TextInputRow() {
        OutlinedTextField(
            value = liveInput,
            onValueChange = { incoming ->
                val raw = incoming.text
                if (raw.isEmpty()) {
                    client.sendShortcut("backspace")
                } else {
                    val typed = raw.replace(liveSentinel, "")
                    if (typed.isNotEmpty()) {
                        for (ch in typed) {
                            when (ch) {
                                '\n' -> client.sendShortcut("enter")
                                else -> client.sendText(ch.toString())
                            }
                        }
                    }
                }
                liveInput = TextFieldValue(liveSentinel, TextRange(1))
            },
            leadingIcon = {
                Icon(
                    imageVector = LucideIcons.Keyboard,
                    contentDescription = s.liveKeyboardDesc,
                    tint = AccentSky,
                    modifier = Modifier.size(18.dp),
                )
            },
            placeholder = { Text(s.liveKeyboardPlaceholder, fontSize = 12.sp) },
            singleLine = true,
            keyboardOptions = KeyboardOptions(
                autoCorrectEnabled = false,
                imeAction = ImeAction.Send,
            ),
            keyboardActions = KeyboardActions(
                onSend = { client.sendShortcut("enter") },
                onDone = { client.sendShortcut("enter") },
            ),
            modifier = Modifier.fillMaxWidth(),
        )
    }

    if (fullscreenMode) {
        // Landscape OR Portrait Maximized: immersive fullscreen remote screen + zoom + floating icon controls
        Box(modifier = Modifier.fillMaxSize().background(Color.Black)) {
            ScreenView(Modifier.fillMaxSize())

            Row(
                modifier = Modifier.align(Alignment.TopEnd).padding(8.dp),
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                if (zoomScale > 1.02f) {
                    IconKey(
                        icon = LucideIcons.RotateCcw,
                        contentDescription = s.resetZoomDesc,
                        tint = AccentSky,
                        container = CardDark.copy(alpha = 0.88f),
                        onClick = { resetZoom() },
                    )
                }
                if (isMaximized) {
                    IconKey(
                        icon = LucideIcons.Minimize2,
                        contentDescription = s.exitMaximizeDesc,
                        container = CardDark.copy(alpha = 0.88f),
                        onClick = {
                            isMaximized = false
                            showOverlay = false
                        },
                    )
                }
                IconKey(
                    icon = LucideIcons.PanelRight,
                    contentDescription = s.controlPanelDesc,
                    highlight = showOverlay,
                    container = CardDark.copy(alpha = 0.88f),
                    onClick = { showOverlay = !showOverlay },
                )
                IconKey(
                    icon = LucideIcons.Power,
                    contentDescription = s.disconnectDesc,
                    tint = AccentRed,
                    container = CardDark.copy(alpha = 0.88f),
                    onClick = onDisconnect,
                )
            }

            if (showOverlay) {
                val panelMod = if (isLandscape) {
                    Modifier
                        .align(Alignment.CenterEnd)
                        .fillMaxHeight()
                        .width(300.dp)
                        .padding(top = 56.dp, end = 8.dp, bottom = 8.dp)
                } else {
                    Modifier
                        .align(Alignment.BottomCenter)
                        .fillMaxWidth()
                        .fillMaxHeight(0.46f)
                        .padding(8.dp)
                }
                Column(
                    modifier = panelMod
                        .clip(RoundedCornerShape(16.dp))
                        .background(CardDark.copy(alpha = 0.94f))
                        .border(1.dp, BorderDark, RoundedCornerShape(16.dp))
                        .imePadding()
                        .padding(10.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    Text(
                        "${connected.host.host} • ${connected.screenWidth}×${connected.screenHeight}",
                        color = AccentGreen,
                        fontSize = 12.sp,
                        fontWeight = FontWeight.Bold,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                    TrackpadPanel(Modifier.weight(1f).fillMaxWidth())
                    TalkbackPttBar()
                    ToolbarKeys()
                    TextInputRow()
                }
            }
        }
    } else {
        // Portrait: status bar -> remote screen -> trackpad panel -> toolbar
        Column(
            modifier = Modifier
                .fillMaxSize()
                .statusBarsPadding()
                .navigationBarsPadding()
                .imePadding()
                .background(BgDark),
        ) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .background(CardDark)
                    .padding(horizontal = 12.dp, vertical = 8.dp),
                horizontalArrangement = Arrangement.spacedBy(6.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    "${connected.host.host} • ${connected.screenWidth}×${connected.screenHeight}",
                    color = AccentGreen,
                    fontSize = 13.sp,
                    fontWeight = FontWeight.Bold,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f),
                )
                IconKey(
                    icon = LucideIcons.Maximize2,
                    contentDescription = s.maximizeScreenDesc,
                    tint = AccentSky,
                    container = Color(0xFF1E293B),
                    onClick = { isMaximized = true },
                )
                IconKey(
                    icon = LucideIcons.Power,
                    contentDescription = s.disconnectDesc,
                    tint = AccentRed,
                    container = Color(0xFF1E293B),
                    onClick = onDisconnect,
                )
            }

            val ratio = (connected.screenWidth.toFloat() / connected.screenHeight.coerceAtLeast(1))
                .coerceIn(0.5f, 3f)
            ScreenView(Modifier.fillMaxWidth().aspectRatio(ratio), showInlineZoomBadge = true)

            TrackpadPanel(
                Modifier
                    .weight(1f)
                    .fillMaxWidth()
                    .padding(horizontal = 8.dp, vertical = 6.dp)
            )

            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .background(CardDark)
                    .padding(8.dp),
                verticalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                TalkbackPttBar()
                ToolbarKeys()
                TextInputRow()
            }
        }
    }

    val pendingStepUp = stepUpFeature
    if (pendingStepUp != null) {
        StepUpAuthDialog(
            feature = pendingStepUp,
            hostAllowCamera = hostAllowCamera,
            hostAllowTalkback = hostAllowTalkback,
            totpInput = stepUpTotp,
            onTotpChange = { stepUpTotp = it },
            onDismiss = { stepUpFeature = null },
            onConfirm = {
                client.requestStepUp(pendingStepUp, stepUpTotp)
                stepUpFeature = null
            },
        )
    }

    if (cameraActive) {
        CameraLiveDialog(
            cameraFrame = cameraFrame,
            audioEnabled = audioEnabled,
            talkbackUnlocked = talkbackUnlocked,
            hostAllowTalkback = hostAllowTalkback,
            onToggleAudio = { client.setAudioEnabled(!audioEnabled) },
            onRequestTalkbackStepUp = { triggerMediaStepUp("talkback") },
            onCloseCamera = { client.stopCamera() },
            talkbackPttContent = { TalkbackPttBar() },
        )
    }

    if (showQualityDialog) {
        StreamQualityDialog(
            screenWidth = connected.screenWidth,
            screenHeight = connected.screenHeight,
            selectedIndex = qualityIdx,
            onSelect = { idx, preset ->
                qualityIdx = idx
                client.sendStreamConfig(preset.scale, preset.quality, preset.fps)
                showQualityDialog = false
            },
            onDismiss = { showQualityDialog = false },
        )
    }

    if (showFileDialog) {
        FileTransferDialog(
            fileList = remoteFiles,
            onDismiss = { showFileDialog = false },
            onUploadClick = { fileUploadPicker.launch(arrayOf("*/*")) },
            onNavigate = { path -> client.listRemoteFiles(path) },
            onDownload = { path -> client.downloadRemoteFile(path) },
        )
    }
}
