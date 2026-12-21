package com.rustremote.desktop.data.device

import android.content.ClipData
import android.content.ClipboardManager
import android.content.ContentValues
import android.content.Context
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.provider.MediaStore
import android.provider.OpenableColumns
import java.io.File
import java.io.FileOutputStream
import java.io.OutputStream

class AndroidClipboardHelper(private val appContext: Context) {
    fun read(): String? {
        return try {
            val cm = appContext.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
            val clip = cm.primaryClip ?: return null
            if (clip.itemCount <= 0) return null
            clip.getItemAt(0).coerceToText(appContext)?.toString()
        } catch (_: Exception) {
            null
        }
    }

    fun write(text: String) {
        try {
            val cm = appContext.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
            cm.setPrimaryClip(ClipData.newPlainText("RustRemoteDesktop", text))
        } catch (_: Exception) {
        }
    }
}

class AndroidFileTransferHelper(private val appContext: Context) {
    private var downloadOut: OutputStream? = null
    var downloadName: String = ""
        private set
    var downloadBytes: Long = 0L
        private set

    fun queryUriMeta(uri: Uri): Pair<String, Long> {
        var name = "upload_${System.currentTimeMillis()}.bin"
        var size = 0L
        try {
            appContext.contentResolver.query(uri, null, null, null, null)?.use { c ->
                val nameIdx = c.getColumnIndex(OpenableColumns.DISPLAY_NAME)
                val sizeIdx = c.getColumnIndex(OpenableColumns.SIZE)
                if (c.moveToFirst()) {
                    if (nameIdx >= 0 && !c.isNull(nameIdx)) name = c.getString(nameIdx)
                    if (sizeIdx >= 0 && !c.isNull(sizeIdx)) size = c.getLong(sizeIdx)
                }
            }
        } catch (_: Exception) {
        }
        return name to size
    }

    fun beginDownload(fileName: String) {
        closeDownload()
        downloadName = fileName
        downloadBytes = 0L
        downloadOut = openDownloadOutputStream(fileName)
    }

    fun writeDownloadChunk(raw: ByteArray) {
        downloadOut?.write(raw)
        downloadBytes += raw.size
    }

    fun closeDownload() {
        try {
            downloadOut?.flush()
            downloadOut?.close()
        } catch (_: Exception) {
        }
        downloadOut = null
    }

    private fun openDownloadOutputStream(fileName: String): OutputStream? {
        return try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                val values = ContentValues().apply {
                    put(MediaStore.Downloads.DISPLAY_NAME, fileName)
                    put(MediaStore.Downloads.RELATIVE_PATH, "${Environment.DIRECTORY_DOWNLOADS}/RustRemote")
                }
                val uri = appContext.contentResolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values)
                uri?.let { appContext.contentResolver.openOutputStream(it) }
            } else {
                @Suppress("DEPRECATION")
                val dir = File(
                    Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS),
                    "RustRemote",
                )
                dir.mkdirs()
                FileOutputStream(File(dir, fileName))
            }
        } catch (_: Exception) {
            null
        }
    }
}
