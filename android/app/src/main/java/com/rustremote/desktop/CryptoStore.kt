package com.rustremote.desktop

import android.content.Context
import android.os.Build
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import org.bouncycastle.crypto.params.Ed25519PrivateKeyParameters
import org.bouncycastle.crypto.signers.Ed25519Signer
import org.json.JSONArray
import org.json.JSONObject
import java.io.BufferedReader
import java.io.InputStreamReader
import java.net.HttpURLConnection
import java.net.URL
import java.security.KeyStore
import java.security.MessageDigest
import java.security.SecureRandom
import java.security.cert.CertificateException
import java.security.cert.X509Certificate
import java.util.UUID
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import javax.crypto.spec.SecretKeySpec
import javax.net.ssl.SSLContext
import javax.net.ssl.SSLSocket
import javax.net.ssl.TrustManager
import javax.net.ssl.X509TrustManager

data class EnrolledHost(
    val host: String,
    val ip: String,
    val port: Int,
    val tlsFp: String,
    val deviceId: String,
    val rendezvousUrl: String = "",
    val rendezvousTopic: String = "",
    val rendezvousKeyB64: String = "",
)

data class EnrollmentPayload(
    val host: String,
    val ip: String,
    val port: Int,
    val tlsFp: String,
    val enrollToken: String,
) {
    companion object {
        fun parseQrJson(raw: String): EnrollmentPayload? {
            return try {
                val obj = JSONObject(raw.trim())
                val ip = obj.optString("ip", "").trim()
                val port = obj.optInt("port", 5901)
                val tlsFp = obj.optString("tls_fp", "").trim()
                val token = obj.optString("enroll_token", "").trim()
                val host = obj.optString("host", ip).trim()
                if (ip.isEmpty() || tlsFp.isEmpty() || token.isEmpty()) null
                else EnrollmentPayload(host, ip, port, tlsFp, token)
            } catch (_: Exception) {
                null
            }
        }
    }
}

class CryptoStore(context: Context) {
    private val appContext = context.applicationContext
    private val prefs = appContext.getSharedPreferences("rust_remote_secure_v1", Context.MODE_PRIVATE)
    private val hostsBackupFile = java.io.File(appContext.filesDir, "enrolled_hosts.json")

    @Synchronized
    fun deviceId(): String {
        val existing = prefs.getString("device_id", null)
        if (!existing.isNullOrBlank()) return existing
        val created = "android-" + UUID.randomUUID().toString().take(12)
        prefs.edit().putString("device_id", created).commit()
        return created
    }

    fun deviceName(): String = "${Build.MANUFACTURER} ${Build.MODEL}".trim()

    fun getLanguageCode(): String = prefs.getString("app_language", "id") ?: "id"

    fun setLanguageCode(code: String) {
        prefs.edit().putString("app_language", code).commit()
    }

    private fun getOrCreateKeystoreAesKey(): SecretKey {
        val ks = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        val alias = "rust_remote_ed25519_wrap_v1"
        val existing = ks.getKey(alias, null) as? SecretKey
        if (existing != null) return existing
        val gen = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
        gen.init(
            KeyGenParameterSpec.Builder(
                alias,
                KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT
            )
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .build()
        )
        return gen.generateKey()
    }

    @Synchronized
    private fun loadOrCreatePrivateKey(): Ed25519PrivateKeyParameters {
        val encB64 = prefs.getString("ed25519_priv_enc_b64", null)
        val ivB64 = prefs.getString("ed25519_priv_iv_b64", null)
        if (!encB64.isNullOrBlank() && !ivB64.isNullOrBlank()) {
            try {
                val cipher = Cipher.getInstance("AES/GCM/NoPadding")
                val iv = Base64.decode(ivB64, Base64.NO_WRAP)
                cipher.init(Cipher.DECRYPT_MODE, getOrCreateKeystoreAesKey(), GCMParameterSpec(128, iv))
                val raw = cipher.doFinal(Base64.decode(encB64, Base64.NO_WRAP))
                if (raw.size == 32) return Ed25519PrivateKeyParameters(raw, 0)
            } catch (_: Exception) {
                // Keystore invalidated; regenerate below
            }
        }
        val key = Ed25519PrivateKeyParameters(SecureRandom())
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.ENCRYPT_MODE, getOrCreateKeystoreAesKey())
        val encrypted = cipher.doFinal(key.encoded)
        prefs.edit()
            .putString("ed25519_priv_enc_b64", Base64.encodeToString(encrypted, Base64.NO_WRAP))
            .putString("ed25519_priv_iv_b64", Base64.encodeToString(cipher.iv, Base64.NO_WRAP))
            .remove("ed25519_priv_b64")
            .commit()
        return key
    }

    fun publicKeyBase64(): String {
        val pub = loadOrCreatePrivateKey().generatePublicKey().encoded
        return Base64.encodeToString(pub, Base64.NO_WRAP)
    }

    fun signBase64(message: ByteArray): String {
        val signer = Ed25519Signer()
        signer.init(true, loadOrCreatePrivateKey())
        signer.update(message, 0, message.size)
        val sig = signer.generateSignature()
        return Base64.encodeToString(sig, Base64.NO_WRAP)
    }

    private fun parseHostsJson(raw: String): List<EnrolledHost> {
        return try {
            val arr = JSONArray(raw)
            val out = mutableListOf<EnrolledHost>()
            for (i in 0 until arr.length()) {
                val o = arr.optJSONObject(i) ?: continue
                val host = o.optString("host", "").trim()
                val ip = o.optString("ip", "").trim()
                val port = o.optInt("port", 5901)
                val tlsFp = o.optString("tlsFp", "").trim()
                val devId = o.optString("deviceId", "").ifBlank { deviceId() }
                if (host.isNotEmpty() && ip.isNotEmpty() && tlsFp.isNotEmpty()) {
                    out.add(
                        EnrolledHost(
                            host = host,
                            ip = ip,
                            port = port,
                            tlsFp = tlsFp,
                            deviceId = devId,
                            rendezvousUrl = o.optString("rendezvousUrl", ""),
                            rendezvousTopic = o.optString("rendezvousTopic", ""),
                            rendezvousKeyB64 = o.optString("rendezvousKeyB64", ""),
                        )
                    )
                }
            }
            out
        } catch (_: Exception) {
            emptyList()
        }
    }

    @Synchronized
    fun listEnrolledHosts(): List<EnrolledHost> {
        val fromPrefs = parseHostsJson(prefs.getString("enrolled_hosts", "[]") ?: "[]")
        if (fromPrefs.isNotEmpty()) return fromPrefs
        // Fallback to atomic file backup if SharedPreferences was interrupted during SIGKILL / upgrade
        if (hostsBackupFile.isFile) {
            val fromFile = try {
                parseHostsJson(hostsBackupFile.readText(Charsets.UTF_8))
            } catch (_: Exception) {
                emptyList()
            }
            if (fromFile.isNotEmpty()) {
                prefs.edit().putString("enrolled_hosts", serializeHosts(fromFile)).commit()
                return fromFile
            }
        }
        return emptyList()
    }

    @Synchronized
    fun saveEnrolledHost(item: EnrolledHost) {
        val list = listEnrolledHosts().filterNot { it.tlsFp == item.tlsFp && it.host == item.host } + item
        persistHosts(list)
    }

    @Synchronized
    fun removeEnrolledHost(item: EnrolledHost) {
        val list = listEnrolledHosts().filterNot { it.tlsFp == item.tlsFp && it.host == item.host }
        persistHosts(list)
    }

    private fun serializeHosts(list: List<EnrolledHost>): String {
        val arr = JSONArray()
        for (h in list) {
            arr.put(
                JSONObject().apply {
                    put("host", h.host)
                    put("ip", h.ip)
                    put("port", h.port)
                    put("tlsFp", h.tlsFp)
                    put("deviceId", h.deviceId)
                    if (h.rendezvousUrl.isNotBlank()) put("rendezvousUrl", h.rendezvousUrl)
                    if (h.rendezvousTopic.isNotBlank()) put("rendezvousTopic", h.rendezvousTopic)
                    if (h.rendezvousKeyB64.isNotBlank()) put("rendezvousKeyB64", h.rendezvousKeyB64)
                }
            )
        }
        return arr.toString()
    }

    @Synchronized
    private fun persistHosts(list: List<EnrolledHost>) {
        val json = serializeHosts(list)
        // 1. Synchronous SharedPreferences commit (flushes immediately before process exit/upgrade)
        prefs.edit().putString("enrolled_hosts", json).commit()
        // 2. Atomic fsync file backup in filesDir
        try {
            val tmp = java.io.File(appContext.filesDir, "enrolled_hosts.json.tmp")
            java.io.FileOutputStream(tmp).use { fos ->
                fos.write(json.toByteArray(Charsets.UTF_8))
                fos.flush()
                fos.fd.sync()
            }
            if (!tmp.renameTo(hostsBackupFile)) {
                hostsBackupFile.writeText(json, Charsets.UTF_8)
                tmp.delete()
            }
        } catch (_: Exception) {
        }
    }

    companion object {
        /** Opens a TLS 1.3 socket with strict constant-time SHA-256 certificate pinning against `expectedFp`. */
        fun openPinnedTlsSocket(ip: String, port: Int, expectedFp: String): SSLSocket {
            val hex = expectedFp.replace(":", "").trim().uppercase()
            if (hex.length != 64 || !hex.all { it in '0'..'9' || it in 'A'..'F' }) {
                throw CertificateException("Invalid SHA-256 TLS fingerprint format")
            }
            val expectedBytes = ByteArray(32) { i ->
                hex.substring(i * 2, i * 2 + 2).toInt(16).toByte()
            }
            val trustManager = object : X509TrustManager {
                override fun checkClientTrusted(chain: Array<X509Certificate>, authType: String) {}
                override fun checkServerTrusted(chain: Array<X509Certificate>, authType: String) {
                    if (chain.isEmpty()) throw CertificateException("Empty server cert chain")
                    val actualBytes = MessageDigest.getInstance("SHA-256").digest(chain[0].encoded)
                    if (!MessageDigest.isEqual(actualBytes, expectedBytes)) {
                        throw CertificateException("TLS SHA-256 fingerprint mismatch! Possible MITM.")
                    }
                }
                override fun getAcceptedIssuers(): Array<X509Certificate> = emptyArray()
            }
            val ctx = SSLContext.getInstance("TLS")
            ctx.init(null, arrayOf<TrustManager>(trustManager), SecureRandom())
            // Prefer IPv4 addresses first so broken IPv6 routes (e.g. Pinggy AAAA -> EHOSTUNREACH) never break connect
            val candidates = java.net.InetAddress.getAllByName(ip)
                .sortedBy { if (it is java.net.Inet4Address) 0 else 1 }
            var lastErr: Exception? = null
            for (addr in candidates) {
                val socket = ctx.socketFactory.createSocket() as SSLSocket
                try {
                    if (socket.supportedProtocols.contains("TLSv1.3")) {
                        socket.enabledProtocols = arrayOf("TLSv1.3")
                    }
                    socket.connect(java.net.InetSocketAddress(addr, port), 8000)
                    socket.soTimeout = 15000
                    socket.tcpNoDelay = true
                    socket.startHandshake()
                    return socket
                } catch (e: Exception) {
                    lastErr = e
                    try {
                        socket.close()
                    } catch (_: Exception) {
                    }
                }
            }
            throw lastErr ?: java.io.IOException("Failed to connect to $ip:$port")
        }

        fun isWebSocketEndpoint(host: String, port: Int): Boolean =
            port == 443 || host.endsWith(".trycloudflare.com", ignoreCase = true)

        /** Opens a standard TLS 1.3 WebSocket (wss://) connection for Cloudflare Quick Tunnel fallback. */
        fun openWebSocketTlsSocket(host: String, port: Int): SSLSocket {
            val sf = javax.net.ssl.SSLSocketFactory.getDefault() as javax.net.ssl.SSLSocketFactory
            val candidates = java.net.InetAddress.getAllByName(host)
                .sortedBy { if (it is java.net.Inet4Address) 0 else 1 }
            var lastErr: Exception? = null
            for (addr in candidates) {
                val socket = sf.createSocket() as SSLSocket
                try {
                    val params = socket.sslParameters
                    params.endpointIdentificationAlgorithm = "HTTPS"
                    params.serverNames = listOf(javax.net.ssl.SNIHostName(host))
                    socket.sslParameters = params
                    if (socket.supportedProtocols.contains("TLSv1.3")) {
                        socket.enabledProtocols = arrayOf("TLSv1.3", "TLSv1.2")
                    }
                    socket.connect(java.net.InetSocketAddress(addr, port), 8000)
                    socket.soTimeout = 15000
                    socket.tcpNoDelay = true
                    socket.startHandshake()

                    // RFC 6455 HTTP/1.1 WebSocket Upgrade
                    val keyBytes = ByteArray(16).also { SecureRandom().nextBytes(it) }
                    val wsKey = Base64.encodeToString(keyBytes, Base64.NO_WRAP)
                    val req = "GET / HTTP/1.1\r\n" +
                        "Host: $host\r\n" +
                        "Upgrade: websocket\r\n" +
                        "Connection: Upgrade\r\n" +
                        "Sec-WebSocket-Key: $wsKey\r\n" +
                        "Sec-WebSocket-Version: 13\r\n" +
                        "Bypass-Tunnel-Reminder: true\r\n\r\n"
                    val out = socket.outputStream
                    out.write(req.toByteArray(Charsets.US_ASCII))
                    out.flush()

                    val inp = socket.inputStream
                    val headerBuf = java.io.ByteArrayOutputStream()
                    var prev3 = 0
                    var prev2 = 0
                    var prev1 = 0
                    while (true) {
                        val b = inp.read()
                        if (b == -1) throw java.io.IOException("EOF during WebSocket upgrade")
                        headerBuf.write(b)
                        if (headerBuf.size() > 8192) throw java.io.IOException("WebSocket response header too large")
                        if (prev3 == '\r'.code && prev2 == '\n'.code && prev1 == '\r'.code && b == '\n'.code) break
                        prev3 = prev2
                        prev2 = prev1
                        prev1 = b
                    }
                    val statusLine = headerBuf.toString("US-ASCII").lineSequence().firstOrNull() ?: ""
                    if (!statusLine.contains(" 101 ")) {
                        throw java.io.IOException("WebSocket upgrade rejected: $statusLine")
                    }
                    return socket
                } catch (e: Exception) {
                    lastErr = e
                    try {
                        socket.close()
                    } catch (_: Exception) {
                    }
                }
            }
            throw lastErr ?: java.io.IOException("Failed to connect WebSocket to $host:$port")
        }

        /**
         * Best-effort E2E AES-256-GCM auto-discovery of the latest tunnel host:port from ntfy.
         * Returns null on any network/timeout/auth-tag failure so caller cleanly falls back to saved host:port.
         */
        fun fetchLatestEndpoint(
            baseUrl: String,
            topic: String,
            keyB64: String,
        ): Pair<String, Int>? {
            if (baseUrl.isBlank() || topic.isBlank() || keyB64.isBlank()) return null
            var conn: HttpURLConnection? = null
            return try {
                val url = URL("${baseUrl.trimEnd('/')}/${topic.trim()}/json?poll=1&since=12h")
                conn = (url.openConnection() as HttpURLConnection).apply {
                    requestMethod = "GET"
                    connectTimeout = 4500
                    readTimeout = 4500
                }
                if (conn.responseCode !in 200..299) return null
                val lines = BufferedReader(InputStreamReader(conn.inputStream, Charsets.UTF_8)).use {
                    it.readLines()
                }
                val keyBytes = Base64.decode(keyB64.trim(), Base64.DEFAULT)
                if (keyBytes.size != 32) return null
                val secretKey = SecretKeySpec(keyBytes, "AES")
                val aad = topic.trim().toByteArray(Charsets.UTF_8)

                for (line in lines.asReversed()) {
                    val trimmed = line.trim()
                    if (trimmed.isEmpty()) continue
                    val env = try {
                        JSONObject(trimmed)
                    } catch (_: Exception) {
                        continue
                    }
                    if (env.optString("event") != "message") continue
                    val msgB64 = env.optString("message", "").trim()
                    if (msgB64.isEmpty()) continue
                    try {
                        val wire = Base64.decode(msgB64, Base64.DEFAULT)
                        if (wire.size < 12 + 16) continue
                        val nonce = wire.copyOfRange(0, 12)
                        val ct = wire.copyOfRange(12, wire.size)
                        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
                        cipher.init(Cipher.DECRYPT_MODE, secretKey, GCMParameterSpec(128, nonce))
                        cipher.updateAAD(aad)
                        val plain = cipher.doFinal(ct)
                        val obj = JSONObject(String(plain, Charsets.UTF_8))
                        val ip = obj.optString("ip", "").trim()
                        val port = obj.optInt("port", 0)
                        if (ip.isNotEmpty() && port in 1..65535) {
                            return ip to port
                        }
                    } catch (_: Exception) {
                        // Invalid/tampered message ignored
                    }
                }
                null
            } catch (_: Exception) {
                null
            } finally {
                try {
                    conn?.disconnect()
                } catch (_: Exception) {
                }
            }
        }
    }
}
