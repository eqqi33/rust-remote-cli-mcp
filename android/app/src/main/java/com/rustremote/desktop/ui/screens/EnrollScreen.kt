package com.rustremote.desktop.ui.screens

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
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
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.google.mlkit.vision.barcode.BarcodeScanning
import com.google.mlkit.vision.common.InputImage
import com.rustremote.desktop.EnrollmentPayload
import com.rustremote.desktop.QrScannerView
import com.rustremote.desktop.domain.model.RemoteUiState
import com.rustremote.desktop.ui.components.StatusBanner
import com.rustremote.desktop.ui.i18n.LocalStrings
import com.rustremote.desktop.ui.theme.AccentSky

@Composable
fun EnrollScreen(
    uiState: RemoteUiState,
    onBack: () -> Unit,
    onEnroll: (EnrollmentPayload, String) -> Unit,
) {
    val s = LocalStrings.current
    var ip by rememberSaveable { mutableStateOf("") }
    var port by rememberSaveable { mutableStateOf("5901") }
    var tlsFp by rememberSaveable { mutableStateOf("") }
    var token by rememberSaveable { mutableStateOf("") }
    var hostName by rememberSaveable { mutableStateOf("Windows-PC") }
    var totp by rememberSaveable { mutableStateOf("") }
    var galleryStatus by rememberSaveable { mutableStateOf("") }
    val context = LocalContext.current

    val galleryPicker = rememberLauncherForActivityResult(
        contract = ActivityResultContracts.GetContent()
    ) { uri ->
        if (uri != null) {
            galleryStatus = s.qrReadingGallery
            try {
                val inputImage = InputImage.fromFilePath(context, uri)
                val scanner = BarcodeScanning.getClient()
                scanner.process(inputImage)
                    .addOnSuccessListener { barcodes ->
                        val parsed = barcodes.firstNotNullOfOrNull { bc ->
                            bc.rawValue?.let { EnrollmentPayload.parseQrJson(it) }
                        }
                        if (parsed != null) {
                            hostName = parsed.host
                            ip = parsed.ip
                            port = parsed.port.toString()
                            tlsFp = parsed.tlsFp
                            token = parsed.enrollToken
                            galleryStatus = s.qrGallerySuccess
                        } else {
                            galleryStatus = s.qrGalleryNotFound
                        }
                    }
                    .addOnFailureListener { e ->
                        galleryStatus = "Gagal membaca gambar: ${e.message ?: "error"}"
                    }
                    .addOnCompleteListener {
                        try {
                            scanner.close()
                        } catch (_: Exception) {
                        }
                    }
            } catch (e: Exception) {
                galleryStatus = "Gagal membuka gambar: ${e.message ?: "error"}"
            }
        }
    }

    Column(
        modifier = Modifier
            .fillMaxSize()
            .statusBarsPadding()
            .navigationBarsPadding()
            .imePadding()
            .verticalScroll(rememberScrollState())
            .padding(20.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(s.enrollTitle, fontSize = 20.sp, fontWeight = FontWeight.Bold, color = Color.White)
            OutlinedButton(onClick = onBack) { Text(s.backButton) }
        }

        StatusBanner(uiState)

        QrScannerView { parsed ->
            hostName = parsed.host
            ip = parsed.ip
            port = parsed.port.toString()
            tlsFp = parsed.tlsFp
            token = parsed.enrollToken
            galleryStatus = s.qrCameraSuccess
        }

        OutlinedButton(
            onClick = { galleryPicker.launch("image/*") },
            modifier = Modifier.fillMaxWidth().height(44.dp),
            shape = RoundedCornerShape(10.dp),
        ) {
            Text(s.pickQrGalleryButton, color = AccentSky, fontWeight = FontWeight.SemiBold)
        }
        if (galleryStatus.isNotEmpty()) {
            Text(galleryStatus, fontSize = 12.sp, color = AccentSky)
        }

        OutlinedTextField(
            value = totp,
            onValueChange = { if (it.length <= 6 && it.all(Char::isDigit)) totp = it },
            label = { Text(s.totpRequiredLabel) },
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
            singleLine = true,
            modifier = Modifier.fillMaxWidth(),
        )
        OutlinedTextField(
            value = ip,
            onValueChange = { ip = it },
            label = { Text(s.hostIpLabel) },
            singleLine = true,
            modifier = Modifier.fillMaxWidth(),
        )
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            OutlinedTextField(
                value = port,
                onValueChange = { port = it },
                label = { Text(s.portLabel) },
                singleLine = true,
                modifier = Modifier.weight(1f),
            )
            OutlinedTextField(
                value = token,
                onValueChange = { token = it },
                label = { Text(s.enrollTokenLabel) },
                singleLine = true,
                modifier = Modifier.weight(2f),
            )
        }
        OutlinedTextField(
            value = tlsFp,
            onValueChange = { tlsFp = it },
            label = { Text(s.tlsFingerprintLabel) },
            singleLine = true,
            modifier = Modifier.fillMaxWidth(),
        )

        Button(
            onClick = {
                val p = port.toIntOrNull() ?: 5901
                onEnroll(EnrollmentPayload(hostName, ip.trim(), p, tlsFp.trim(), token.trim()), totp)
            },
            enabled = ip.isNotBlank() && token.isNotBlank() && tlsFp.isNotBlank() && totp.length == 6 && uiState !is RemoteUiState.Busy,
            modifier = Modifier.fillMaxWidth().height(48.dp),
            shape = RoundedCornerShape(12.dp),
        ) {
            Text(s.enrollSubmitButton, fontWeight = FontWeight.Bold)
        }
    }
}
