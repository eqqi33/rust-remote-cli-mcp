package com.rustremote.desktop.domain.model

import com.rustremote.desktop.EnrolledHost

sealed interface RemoteUiState {
    data object Idle : RemoteUiState
    data class Busy(val message: String) : RemoteUiState
    data class Error(val message: String) : RemoteUiState
    data class EnrolledOk(val host: String) : RemoteUiState
    data class Connected(
        val host: EnrolledHost,
        val screenWidth: Int,
        val screenHeight: Int,
    ) : RemoteUiState
}

data class RemoteFileEntry(
    val name: String,
    val path: String,
    val isDir: Boolean,
    val size: Long,
)

data class RemoteFileList(
    val path: String,
    val parent: String?,
    val entries: List<RemoteFileEntry>,
)

data class QualityPreset(
    val label: String,
    val desc: String,
    val scale: Float,
    val quality: Int,
    val fps: Int,
)

val QualityPresets = listOf(
    QualityPreset("Hemat", "Resolusi 40% • JPEG 40 • 15 fps (sinyal lemah)", 0.40f, 40, 15),
    QualityPreset("Seimbang", "Resolusi 60% • JPEG 50 • 20 fps (rekomendasi 4G/5G)", 0.60f, 50, 20),
    QualityPreset("Tajam", "Resolusi 80% • JPEG 60 • 20 fps (Wi-Fi cepat)", 0.80f, 60, 20),
    QualityPreset("Asli", "Resolusi 100% • JPEG 70 • 15 fps (LAN)", 1.0f, 70, 15),
)
