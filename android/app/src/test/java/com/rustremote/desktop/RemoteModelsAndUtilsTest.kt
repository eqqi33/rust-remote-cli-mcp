package com.rustremote.desktop

import com.rustremote.desktop.domain.model.QualityPresets
import com.rustremote.desktop.ui.components.formatFileSize
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class RemoteModelsAndUtilsTest {
    @Test
    fun enrollmentPayloadParsesValidQrJson() {
        val raw = """{"host":"MY-PC","ip":"demo.trycloudflare.com","port":443,"tls_fp":"AA:BB:CC","enroll_token":"TOK123"}"""
        val parsed = EnrollmentPayload.parseQrJson(raw)
        assertNotNull(parsed)
        assertEquals("MY-PC", parsed!!.host)
        assertEquals("demo.trycloudflare.com", parsed.ip)
        assertEquals(443, parsed.port)
        assertEquals("AA:BB:CC", parsed.tlsFp)
        assertEquals("TOK123", parsed.enrollToken)
    }

    @Test
    fun enrollmentPayloadRejectsMissingFieldsOrInvalidJson() {
        assertNull(EnrollmentPayload.parseQrJson("""{"ip":"1.2.3.4"}"""))
        assertNull(EnrollmentPayload.parseQrJson("not-json"))
        assertNull(EnrollmentPayload.parseQrJson(""))
    }

    @Test
    fun webSocketEndpointDetectionMatchesTunnelDomains() {
        assertTrue(CryptoStore.isWebSocketEndpoint("abc.trycloudflare.com", 443))
        assertTrue(CryptoStore.isWebSocketEndpoint("xyz.serveousercontent.com", 443))
        assertTrue(CryptoStore.isWebSocketEndpoint("app.loca.lt", 443))
        assertTrue(CryptoStore.isWebSocketEndpoint("room.tunnl.gg", 443))
        assertTrue(CryptoStore.isWebSocketEndpoint("demo.lhr.life", 443))
        assertFalse(CryptoStore.isWebSocketEndpoint("192.168.1.5", 5901))
        assertFalse(CryptoStore.isWebSocketEndpoint("a.pinggy.link", 34567))
    }

    @Test
    fun formatFileSizeFormatsBytesKilobytesAndMegabytes() {
        assertEquals("512B", formatFileSize(512))
        assertEquals("2KB", formatFileSize(2048))
        assertTrue(formatFileSize(3L * 1024L * 1024L).endsWith("MB"))
    }

    @Test
    fun qualityPresetsStayWithinValidProtocolBounds() {
        assertEquals(4, QualityPresets.size)
        for (p in QualityPresets) {
            assertTrue(p.scale in 0.35f..1.0f)
            assertTrue(p.quality in 25..90)
            assertTrue(p.fps in 4..30)
        }
    }
}
