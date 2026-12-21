package com.rustremote.desktop

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import androidx.core.app.NotificationCompat
import androidx.core.content.ContextCompat

/**
 * Foreground Service that keeps the TLS 1.3 remote desktop session alive when the user
 * switches to other apps, and displays an ongoing push notification with a "Putus" action.
 */
class RemoteSessionService : Service() {
    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        when (intent?.action) {
            ACTION_DISCONNECT -> {
                RemoteSessionHolder.client(applicationContext).disconnect()
                stopForeground(STOP_FOREGROUND_REMOVE)
                stopSelf()
                return START_NOT_STICKY
            }
            ACTION_STOP -> {
                stopForeground(STOP_FOREGROUND_REMOVE)
                stopSelf()
                return START_NOT_STICKY
            }
            else -> {
                val hostName = intent?.getStringExtra(EXTRA_HOST) ?: "Laptop"
                val notification = buildNotification(hostName)
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                    startForeground(
                        NOTIFICATION_ID,
                        notification,
                        ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC,
                    )
                } else {
                    startForeground(NOTIFICATION_ID, notification)
                }
                return START_STICKY
            }
        }
    }

    private fun buildNotification(hostName: String): Notification {
        ensureChannel()

        val openIntent = Intent(this, MainActivity::class.java).apply {
            flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
        }
        val openPending = PendingIntent.getActivity(
            this,
            0,
            openIntent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )

        val disconnectIntent = Intent(this, RemoteSessionService::class.java).apply {
            action = ACTION_DISCONNECT
        }
        val disconnectPending = PendingIntent.getService(
            this,
            1,
            disconnectIntent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )

        return NotificationCompat.Builder(this, CHANNEL_ID)
            .setSmallIcon(android.R.drawable.stat_sys_data_bluetooth)
            .setContentTitle("Terhubung ke $hostName")
            .setContentText("Sesi Remote Desktop TLS 1.3 aktif. Ketuk untuk kembali.")
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setPriority(NotificationCompat.PRIORITY_LOW)
            .setCategory(NotificationCompat.CATEGORY_SERVICE)
            .setContentIntent(openPending)
            .addAction(
                android.R.drawable.ic_menu_close_clear_cancel,
                "Putus",
                disconnectPending,
            )
            .build()
    }

    private fun ensureChannel() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            val nm = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
            if (nm.getNotificationChannel(CHANNEL_ID) == null) {
                val ch = NotificationChannel(
                    CHANNEL_ID,
                    "Koneksi Remote Desktop",
                    NotificationManager.IMPORTANCE_LOW,
                ).apply {
                    description = "Notifikasi status koneksi aktif Rust Remote Desktop 2FA"
                    setShowBadge(false)
                }
                nm.createNotificationChannel(ch)
            }
        }
    }

    companion object {
        private const val CHANNEL_ID = "rust_remote_session_v1"
        private const val NOTIFICATION_ID = 5901
        private const val ACTION_START = "com.rustremote.desktop.ACTION_START"
        private const val ACTION_STOP = "com.rustremote.desktop.ACTION_STOP"
        const val ACTION_DISCONNECT = "com.rustremote.desktop.ACTION_DISCONNECT"
        private const val EXTRA_HOST = "extra_host"

        fun start(ctx: Context, hostName: String) {
            val intent = Intent(ctx.applicationContext, RemoteSessionService::class.java).apply {
                action = ACTION_START
                putExtra(EXTRA_HOST, hostName)
            }
            try {
                ContextCompat.startForegroundService(ctx.applicationContext, intent)
            } catch (_: Exception) {
            }
        }

        fun stop(ctx: Context) {
            val intent = Intent(ctx.applicationContext, RemoteSessionService::class.java).apply {
                action = ACTION_STOP
            }
            try {
                ctx.applicationContext.startService(intent)
            } catch (_: Exception) {
            }
        }
    }
}

object RemoteSessionHolder {
    @Volatile
    private var storeInst: CryptoStore? = null

    @Volatile
    private var clientInst: RemoteDesktopClient? = null

    fun store(ctx: Context): CryptoStore =
        storeInst ?: synchronized(this) {
            storeInst ?: CryptoStore(ctx.applicationContext).also { storeInst = it }
        }

    fun client(ctx: Context): RemoteDesktopClient =
        clientInst ?: synchronized(this) {
            clientInst ?: RemoteDesktopClient(ctx.applicationContext, store(ctx)).also {
                clientInst = it
            }
        }
}
