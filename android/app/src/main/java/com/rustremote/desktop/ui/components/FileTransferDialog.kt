package com.rustremote.desktop.ui.components

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import com.rustremote.desktop.domain.model.RemoteFileList
import com.rustremote.desktop.ui.i18n.LocalStrings
import com.rustremote.desktop.ui.theme.AccentGreen
import com.rustremote.desktop.ui.theme.AccentSky
import com.rustremote.desktop.ui.theme.BorderDark
import com.rustremote.desktop.ui.theme.CardDark

@Composable
fun FileTransferDialog(
    fileList: RemoteFileList?,
    onDismiss: () -> Unit,
    onUploadClick: () -> Unit,
    onNavigate: (String) -> Unit,
    onDownload: (String) -> Unit,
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
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(s.fileTransferTitle, fontWeight = FontWeight.Bold, color = Color.White, fontSize = 15.sp)
                OutlinedButton(onClick = onDismiss) { Text(s.closeButton, fontSize = 12.sp) }
            }

            Button(
                onClick = onUploadClick,
                modifier = Modifier.fillMaxWidth(),
                shape = RoundedCornerShape(10.dp),
            ) {
                Text(s.uploadFileButton, fontWeight = FontWeight.Bold)
            }

            Text(
                text = "${s.laptopFolderPrefix} ${fileList?.path ?: s.loadingLabel}",
                fontSize = 11.sp,
                color = AccentSky,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )

            val parent = fileList?.parent
            if (!parent.isNullOrBlank()) {
                OutlinedButton(
                    onClick = { onNavigate(parent) },
                    modifier = Modifier.fillMaxWidth(),
                    shape = RoundedCornerShape(8.dp),
                ) {
                    Text(s.parentFolderButton, fontSize = 12.sp)
                }
            }

            LazyColumn(
                modifier = Modifier
                    .fillMaxWidth()
                    .heightIn(min = 160.dp, max = 300.dp),
                verticalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                val entries = fileList?.entries ?: emptyList()
                items(entries) { entry ->
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .clip(RoundedCornerShape(8.dp))
                            .background(Color(0xFF1E293B))
                            .clickable {
                                if (entry.isDir) {
                                    onNavigate(entry.path)
                                } else {
                                    onDownload(entry.path)
                                }
                            }
                            .padding(horizontal = 10.dp, vertical = 9.dp),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text(
                            text = if (entry.isDir) "📁 ${entry.name}" else "📄 ${entry.name}",
                            color = Color.White,
                            fontSize = 12.sp,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                            modifier = Modifier.weight(1f),
                        )
                        Text(
                            text = if (entry.isDir) s.openLabel else formatFileSize(entry.size),
                            color = if (entry.isDir) AccentSky else AccentGreen,
                            fontSize = 11.sp,
                        )
                    }
                }
            }
        }
    }
}
