package com.rustremote.desktop.ui.components

import android.graphics.Bitmap
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import com.rustremote.desktop.LucideIcons
import com.rustremote.desktop.domain.model.QualityPreset
import com.rustremote.desktop.domain.model.QualityPresets
import com.rustremote.desktop.ui.i18n.LocalStrings
import com.rustremote.desktop.ui.theme.AccentGreen
import com.rustremote.desktop.ui.theme.AccentRed
import com.rustremote.desktop.ui.theme.AccentSky
import com.rustremote.desktop.ui.theme.BorderDark
import com.rustremote.desktop.ui.theme.CardDark

@Composable
fun StepUpAuthDialog(
    feature: String,
    hostAllowCamera: Boolean,
    hostAllowTalkback: Boolean,
    totpInput: String,
    onTotpChange: (String) -> Unit,
    onDismiss: () -> Unit,
    onConfirm: () -> Unit,
) {
    val s = LocalStrings.current
    val isCombined = feature == "media"
    val isCam = feature == "camera"
    val hostAllowed = when (feature) {
        "media" -> hostAllowCamera || hostAllowTalkback
        "camera" -> hostAllowCamera
        else -> hostAllowTalkback
    }
    Dialog(onDismissRequest = onDismiss) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .clip(RoundedCornerShape(16.dp))
                .background(CardDark)
                .border(1.dp, BorderDark, RoundedCornerShape(16.dp))
                .padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Text(
                when {
                    isCombined -> s.stepUpTitleCombined
                    isCam -> s.stepUpTitleCamera
                    else -> s.stepUpTitleTalkback
                },
                fontWeight = FontWeight.Bold,
                color = Color.White,
                fontSize = 15.sp,
            )
            Text(
                when {
                    isCombined -> s.stepUpDescCombined
                    isCam -> s.stepUpDescCamera
                    else -> s.stepUpDescTalkback
                },
                fontSize = 11.sp,
                color = Color(0xFF94A3B8),
            )
            if (!hostAllowed) {
                Text(
                    s.stepUpHostLockedWarn,
                    fontSize = 11.sp,
                    color = Color(0xFFFCA5A5),
                )
            }
            OutlinedTextField(
                value = totpInput,
                onValueChange = { if (it.length <= 6 && it.all(Char::isDigit)) onTotpChange(it) },
                label = { Text(s.stepUpTotpLabel) },
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                singleLine = true,
                modifier = Modifier.fillMaxWidth(),
            )
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedButton(
                    onClick = onDismiss,
                    modifier = Modifier.weight(1f),
                ) { Text(s.cancelButton) }
                Button(
                    onClick = onConfirm,
                    enabled = totpInput.length == 6,
                    modifier = Modifier.weight(1f),
                ) { Text(s.activateButton) }
            }
        }
    }
}

@Composable
fun CameraLiveDialog(
    cameraFrame: Bitmap?,
    audioEnabled: Boolean,
    talkbackUnlocked: Boolean,
    hostAllowTalkback: Boolean,
    onToggleAudio: () -> Unit,
    onRequestTalkbackStepUp: () -> Unit,
    onCloseCamera: () -> Unit,
    talkbackPttContent: @Composable () -> Unit,
) {
    val s = LocalStrings.current
    Dialog(onDismissRequest = onCloseCamera) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .clip(RoundedCornerShape(16.dp))
                .background(CardDark)
                .border(1.dp, AccentGreen, RoundedCornerShape(16.dp))
                .padding(12.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    s.cameraLiveHeader,
                    color = AccentGreen,
                    fontWeight = FontWeight.Bold,
                    fontSize = 13.sp,
                )
                Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    IconKey(
                        icon = if (audioEnabled) LucideIcons.Volume2 else LucideIcons.VolumeX,
                        contentDescription = if (audioEnabled) "Mute Audio" else "Enable Audio",
                        highlight = audioEnabled,
                        onClick = onToggleAudio,
                    )
                    IconKey(
                        icon = LucideIcons.X,
                        contentDescription = s.closeButton,
                        tint = AccentRed,
                        container = Color(0xFF1E293B),
                        onClick = onCloseCamera,
                    )
                }
            }
            Box(
                modifier = Modifier
                    .fillMaxWidth()
                    .aspectRatio(4f / 3f)
                    .clip(RoundedCornerShape(12.dp))
                    .background(Color.Black),
                contentAlignment = Alignment.Center,
            ) {
                if (cameraFrame != null) {
                    Image(
                        bitmap = cameraFrame.asImageBitmap(),
                        contentDescription = s.cameraLiveHeader,
                        modifier = Modifier.fillMaxSize(),
                        contentScale = ContentScale.Fit,
                    )
                } else {
                    Text(s.cameraOpening, color = Color(0xFF94A3B8), fontSize = 12.sp)
                }
            }
            if (talkbackUnlocked) {
                talkbackPttContent()
            } else if (hostAllowTalkback) {
                OutlinedButton(
                    onClick = onRequestTalkbackStepUp,
                    modifier = Modifier.fillMaxWidth(),
                    shape = RoundedCornerShape(10.dp),
                ) {
                    Text(s.enablePttButton, fontSize = 12.sp)
                }
            }
            Button(
                onClick = onCloseCamera,
                modifier = Modifier.fillMaxWidth(),
                colors = ButtonDefaults.buttonColors(containerColor = Color(0xFF3F1219), contentColor = AccentRed),
                shape = RoundedCornerShape(10.dp),
            ) { Text(s.stopCameraButton, fontWeight = FontWeight.Bold) }
        }
    }
}

@Composable
fun StreamQualityDialog(
    screenWidth: Int,
    screenHeight: Int,
    selectedIndex: Int,
    onSelect: (Int, QualityPreset) -> Unit,
    onDismiss: () -> Unit,
) {
    val s = LocalStrings.current
    Dialog(onDismissRequest = onDismiss) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .clip(RoundedCornerShape(16.dp))
                .background(CardDark)
                .border(1.dp, BorderDark, RoundedCornerShape(16.dp))
                .padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Text(s.qualityTitle, fontWeight = FontWeight.Bold, color = Color.White, fontSize = 15.sp)
            Text(
                s.qualityDescTemplate(screenWidth, screenHeight),
                fontSize = 11.sp,
                color = AccentSky,
            )
            QualityPresets.forEachIndexed { idx, p ->
                val selected = idx == selectedIndex
                Column(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(10.dp))
                        .background(if (selected) Color(0xFF0F291E) else Color(0xFF1E293B))
                        .border(
                            1.dp,
                            if (selected) AccentGreen else BorderDark,
                            RoundedCornerShape(10.dp),
                        )
                        .clickable { onSelect(idx, p) }
                        .padding(12.dp),
                ) {
                    Text(p.label, color = Color.White, fontWeight = FontWeight.Bold, fontSize = 13.sp)
                    Text(p.desc, color = Color(0xFF94A3B8), fontSize = 11.sp)
                }
            }
        }
    }
}
