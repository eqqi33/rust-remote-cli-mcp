package com.rustremote.desktop.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import com.rustremote.desktop.CryptoStore
import com.rustremote.desktop.EnrolledHost
import com.rustremote.desktop.LucideIcons
import com.rustremote.desktop.domain.model.RemoteUiState
import com.rustremote.desktop.ui.components.IconKey
import com.rustremote.desktop.ui.components.StatusBanner
import com.rustremote.desktop.ui.i18n.AppLanguage
import com.rustremote.desktop.ui.i18n.LocalStrings
import com.rustremote.desktop.ui.theme.AccentGreen
import com.rustremote.desktop.ui.theme.AccentRed
import com.rustremote.desktop.ui.theme.AccentSky
import com.rustremote.desktop.ui.theme.BorderDark
import com.rustremote.desktop.ui.theme.CardDark

@Composable
fun HomeDevicesScreen(
    store: CryptoStore,
    hosts: List<EnrolledHost>,
    uiState: RemoteUiState,
    language: AppLanguage,
    onChangeLanguage: (AppLanguage) -> Unit,
    onAddDevice: () -> Unit,
    onConnect: (EnrolledHost, String, String) -> Unit,
    onUpdateEndpoint: (EnrolledHost, String, Int) -> Unit,
    onRemove: (EnrolledHost) -> Unit,
) {
    val s = LocalStrings.current
    var totpInput by rememberSaveable { mutableStateOf("") }
    var sessionCodeInput by rememberSaveable { mutableStateOf("") }
    var editingHost by remember { mutableStateOf<EnrolledHost?>(null) }

    Column(
        modifier = Modifier
            .fillMaxSize()
            .statusBarsPadding()
            .navigationBarsPadding()
            .imePadding()
            .verticalScroll(rememberScrollState())
            .padding(20.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                text = s.appTitle,
                fontSize = 20.sp,
                fontWeight = FontWeight.Bold,
                color = Color(0xFFF8FAFC),
                modifier = Modifier.weight(1f),
            )
            Row(
                modifier = Modifier
                    .clip(RoundedCornerShape(10.dp))
                    .background(CardDark)
                    .border(1.dp, BorderDark, RoundedCornerShape(10.dp))
                    .padding(2.dp),
                horizontalArrangement = Arrangement.spacedBy(2.dp),
            ) {
                AppLanguage.entries.forEach { lang ->
                    val selected = lang == language
                    Box(
                        modifier = Modifier
                            .clip(RoundedCornerShape(8.dp))
                            .background(if (selected) AccentGreen else Color.Transparent)
                            .clickable { onChangeLanguage(lang) }
                            .padding(horizontal = 10.dp, vertical = 6.dp),
                        contentAlignment = Alignment.Center,
                    ) {
                        Text(
                            text = lang.shortLabel,
                            fontSize = 11.sp,
                            fontWeight = FontWeight.Bold,
                            color = if (selected) Color(0xFF052E16) else Color(0xFF94A3B8),
                        )
                    }
                }
            }
        }
        Text(
            text = "${s.homeSubtitlePrefix} ${store.deviceId()}",
            fontSize = 12.sp,
            color = Color(0xFF94A3B8),
        )

        StatusBanner(uiState)

        Button(
            onClick = onAddDevice,
            modifier = Modifier.fillMaxWidth().height(48.dp),
            shape = RoundedCornerShape(12.dp),
        ) {
            Text(s.addLaptopButton, fontWeight = FontWeight.Bold)
        }

        if (hosts.isEmpty()) {
            Box(
                modifier = Modifier
                    .fillMaxWidth()
                    .clip(RoundedCornerShape(16.dp))
                    .background(CardDark)
                    .border(1.dp, BorderDark, RoundedCornerShape(16.dp))
                    .padding(18.dp)
            ) {
                Text(
                    text = s.noLaptopGuide,
                    fontSize = 13.sp,
                    color = Color(0xFFCBD5E1),
                )
            }
        } else {
            OutlinedTextField(
                value = sessionCodeInput,
                onValueChange = { if (it.length <= 12) sessionCodeInput = it.uppercase() },
                label = { Text(s.sessionCodeLabel) },
                keyboardOptions = KeyboardOptions(
                    capitalization = KeyboardCapitalization.Characters,
                    autoCorrectEnabled = false,
                ),
                singleLine = true,
                modifier = Modifier.fillMaxWidth(),
            )

            OutlinedTextField(
                value = totpInput,
                onValueChange = { if (it.length <= 6 && it.all(Char::isDigit)) totpInput = it },
                label = { Text(s.totpCodeLabel) },
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                singleLine = true,
                modifier = Modifier.fillMaxWidth(),
            )

            hosts.forEach { host ->
                Column(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(16.dp))
                        .background(CardDark)
                        .border(1.dp, BorderDark, RoundedCornerShape(16.dp))
                        .padding(16.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    Text(host.host, fontSize = 16.sp, fontWeight = FontWeight.Bold, color = Color.White)
                    Text("${host.ip}:${host.port}", fontSize = 13.sp, color = AccentSky)
                    if (host.rendezvousTopic.isNotBlank()) {
                        Text(
                            s.autoDiscoveryActive,
                            fontSize = 11.sp,
                            color = AccentGreen,
                        )
                    }
                    Text(
                        "TLS Pin: ${host.tlsFp.take(29)}...",
                        fontSize = 11.sp,
                        color = Color(0xFF94A3B8),
                    )
                    Row(
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Button(
                            onClick = { onConnect(host, totpInput, sessionCodeInput) },
                            enabled = totpInput.length == 6 &&
                                sessionCodeInput.trim().length >= 4 &&
                                uiState !is RemoteUiState.Busy,
                            modifier = Modifier.weight(1f).height(42.dp),
                            shape = RoundedCornerShape(10.dp),
                        ) {
                            Text(s.connectButton, fontSize = 12.sp, fontWeight = FontWeight.Bold)
                        }
                        IconKey(
                            icon = LucideIcons.Pencil,
                            contentDescription = s.editHostDesc,
                            tint = AccentSky,
                            container = Color(0xFF1E293B),
                            onClick = { editingHost = host },
                        )
                        IconKey(
                            icon = LucideIcons.Trash2,
                            contentDescription = s.removeHostDesc,
                            tint = AccentRed,
                            container = Color(0xFF1E293B),
                            onClick = { onRemove(host) },
                        )
                    }
                }
            }
        }
    }

    val target = editingHost
    if (target != null) {
        EditHostEndpointDialog(
            target = target,
            onDismiss = { editingHost = null },
            onSave = { newIp, newPort ->
                onUpdateEndpoint(target, newIp, newPort)
                editingHost = null
            },
        )
    }
}

@Composable
private fun EditHostEndpointDialog(
    target: EnrolledHost,
    onDismiss: () -> Unit,
    onSave: (String, Int) -> Unit,
) {
    val s = LocalStrings.current
    var editIp by remember(target) { mutableStateOf(target.ip) }
    var editPort by remember(target) { mutableStateOf(target.port.toString()) }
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
            Text("${s.editHostTitlePrefix} (${target.host})", fontWeight = FontWeight.Bold, color = Color.White, fontSize = 15.sp)
            Text(
                s.editHostHint,
                fontSize = 11.sp,
                color = Color(0xFF94A3B8),
            )
            OutlinedTextField(
                value = editIp,
                onValueChange = { editIp = it },
                label = { Text(s.hostIpLabel) },
                singleLine = true,
                modifier = Modifier.fillMaxWidth(),
            )
            OutlinedTextField(
                value = editPort,
                onValueChange = { if (it.all(Char::isDigit)) editPort = it },
                label = { Text(s.portLabel) },
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                singleLine = true,
                modifier = Modifier.fillMaxWidth(),
            )
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                OutlinedButton(
                    onClick = onDismiss,
                    modifier = Modifier.weight(1f),
                ) { Text(s.cancelButton) }
                Button(
                    onClick = {
                        val p = editPort.toIntOrNull()
                        if (editIp.isNotBlank() && p != null && p in 1..65535) {
                            onSave(editIp.trim(), p)
                        }
                    },
                    modifier = Modifier.weight(1f),
                ) { Text(s.saveButton) }
            }
        }
    }
}
