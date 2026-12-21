package com.rustremote.desktop.ui.components

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.rustremote.desktop.domain.model.RemoteUiState
import com.rustremote.desktop.ui.i18n.LocalStrings
import com.rustremote.desktop.ui.theme.AccentGreen
import com.rustremote.desktop.ui.theme.AccentSky
import com.rustremote.desktop.ui.theme.BorderDark

fun formatFileSize(bytes: Long): String {
    return when {
        bytes < 1024L -> "${bytes}B"
        bytes < 1024L * 1024L -> "${bytes / 1024L}KB"
        else -> String.format("%.1fMB", bytes / (1024.0 * 1024.0))
    }
}

@Composable
fun IconKey(
    icon: ImageVector,
    contentDescription: String,
    highlight: Boolean = false,
    tint: Color = Color.White,
    container: Color = Color(0xFF1E293B),
    modifier: Modifier = Modifier,
    onClick: () -> Unit,
) {
    val bg = if (highlight) AccentGreen else container
    val fg = if (highlight) Color(0xFF052E16) else tint
    Box(
        modifier = modifier
            .size(40.dp)
            .clip(RoundedCornerShape(10.dp))
            .background(bg)
            .border(1.dp, if (highlight) AccentGreen else BorderDark, RoundedCornerShape(10.dp))
            .clickable(onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        Icon(
            imageVector = icon,
            contentDescription = contentDescription,
            tint = fg,
            modifier = Modifier.size(18.dp),
        )
    }
}

@Composable
fun StatusBanner(uiState: RemoteUiState) {
    when (uiState) {
        is RemoteUiState.Busy -> {
            Box(
                modifier = Modifier
                    .fillMaxWidth()
                    .clip(RoundedCornerShape(12.dp))
                    .background(Color(0xFF12334D))
                    .padding(12.dp)
            ) { Text(uiState.message, color = AccentSky, fontSize = 12.sp) }
        }
        is RemoteUiState.Error -> {
            Box(
                modifier = Modifier
                    .fillMaxWidth()
                    .clip(RoundedCornerShape(12.dp))
                    .background(Color(0xFF3F1219))
                    .padding(12.dp)
            ) { Text(uiState.message, color = Color(0xFFFCA5A5), fontSize = 12.sp) }
        }
        is RemoteUiState.EnrolledOk -> {
            val s = LocalStrings.current
            Box(
                modifier = Modifier
                    .fillMaxWidth()
                    .clip(RoundedCornerShape(12.dp))
                    .background(Color(0xFF0F291E))
                    .padding(12.dp)
            ) {
                Text(
                    s.enrolledOkTemplate(uiState.host),
                    color = AccentGreen,
                    fontSize = 12.sp,
                )
            }
        }
        else -> Spacer(modifier = Modifier.height(0.dp))
    }
}
