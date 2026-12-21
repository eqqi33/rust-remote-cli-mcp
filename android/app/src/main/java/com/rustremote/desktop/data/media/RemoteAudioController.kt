package com.rustremote.desktop.data.media

import android.annotation.SuppressLint
import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioRecord
import android.media.AudioTrack
import android.media.MediaRecorder
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch

/**
 * Manages laptop->Android AudioTrack playback (16 kHz mono PCM16) and
 * Android->laptop AudioRecord Push-to-Talk streaming.
 */
class RemoteAudioController(
    private val scope: CoroutineScope,
    private val onSendMicChunk: (ByteArray) -> Unit,
    private val onMicOpenFailed: () -> Unit,
) {
    private val _pttTransmitting = MutableStateFlow(false)
    val pttTransmitting: StateFlow<Boolean> = _pttTransmitting

    @Volatile
    private var audioTrack: AudioTrack? = null

    @Volatile
    private var pttJob: Job? = null

    fun playAudioChunk(pcm: ByteArray) {
        try {
            var trk = audioTrack
            if (trk == null) {
                val minBuf = AudioTrack.getMinBufferSize(
                    SAMPLE_RATE,
                    AudioFormat.CHANNEL_OUT_MONO,
                    AudioFormat.ENCODING_PCM_16BIT,
                ).coerceAtLeast(6400)
                val attrs = AudioAttributes.Builder()
                    .setUsage(AudioAttributes.USAGE_MEDIA)
                    .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH)
                    .build()
                val fmt = AudioFormat.Builder()
                    .setSampleRate(SAMPLE_RATE)
                    .setChannelMask(AudioFormat.CHANNEL_OUT_MONO)
                    .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                    .build()
                trk = AudioTrack.Builder()
                    .setAudioAttributes(attrs)
                    .setAudioFormat(fmt)
                    .setBufferSizeInBytes(minBuf)
                    .setTransferMode(AudioTrack.MODE_STREAM)
                    .build()
                trk.play()
                audioTrack = trk
            }
            trk.write(pcm, 0, pcm.size)
        } catch (_: Exception) {
        }
    }

    fun releaseAudioTrack() {
        val trk = audioTrack
        audioTrack = null
        try {
            trk?.stop()
            trk?.release()
        } catch (_: Exception) {
        }
    }

    @SuppressLint("MissingPermission")
    fun startPtt(canTransmit: () -> Boolean) {
        if (!canTransmit() || _pttTransmitting.value) return
        _pttTransmitting.value = true
        pttJob?.cancel()
        pttJob = scope.launch {
            val minBuf = AudioRecord.getMinBufferSize(
                SAMPLE_RATE,
                AudioFormat.CHANNEL_IN_MONO,
                AudioFormat.ENCODING_PCM_16BIT,
            ).coerceAtLeast(3200)
            var rec: AudioRecord? = null
            try {
                rec = AudioRecord(
                    MediaRecorder.AudioSource.VOICE_COMMUNICATION,
                    SAMPLE_RATE,
                    AudioFormat.CHANNEL_IN_MONO,
                    AudioFormat.ENCODING_PCM_16BIT,
                    minBuf * 2,
                )
                if (rec.state != AudioRecord.STATE_INITIALIZED) {
                    onMicOpenFailed()
                    return@launch
                }
                rec.startRecording()
                val buf = ByteArray(3200) // 100ms @ 16kHz mono 16-bit
                while (_pttTransmitting.value && canTransmit()) {
                    val n = rec.read(buf, 0, buf.size)
                    if (n > 0) {
                        onSendMicChunk(buf.copyOf(n))
                    }
                }
            } catch (_: Exception) {
            } finally {
                _pttTransmitting.value = false
                try {
                    rec?.stop()
                    rec?.release()
                } catch (_: Exception) {
                }
            }
        }
    }

    fun stopPtt() {
        _pttTransmitting.value = false
        pttJob?.cancel()
        pttJob = null
    }

    fun releaseAll() {
        stopPtt()
        releaseAudioTrack()
    }

    companion object {
        private const val SAMPLE_RATE = 16000
    }
}
