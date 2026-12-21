package com.rustremote.desktop.data.network

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.DataInputStream
import java.io.DataOutputStream
import java.io.EOFException

class FrameCodecTest {
    @Test
    fun rawTlsFrameRoundtrip() {
        val baos = ByteArrayOutputStream()
        val payload = """{"type":"ping"}""".toByteArray(Charsets.UTF_8)
        FrameCodec.writeFrame(DataOutputStream(baos), FrameCodec.FRAME_JSON, payload, isWs = false)

        val (kind, decoded) = FrameCodec.readFrame(
            DataInputStream(ByteArrayInputStream(baos.toByteArray())),
            isWs = false,
        )
        assertEquals(FrameCodec.FRAME_JSON, kind)
        assertArrayEquals(payload, decoded)
    }

    @Test
    fun webSocketFrameRoundtripSmallAndMediumPayloads() {
        val sizes = listOf(12, 300, 70_000)
        for (size in sizes) {
            val payload = ByteArray(size) { (it * 31 and 0xFF).toByte() }
            val baos = ByteArrayOutputStream()
            FrameCodec.writeFrame(DataOutputStream(baos), FrameCodec.FRAME_JPEG, payload, isWs = true)

            val (kind, decoded) = FrameCodec.readFrame(
                DataInputStream(ByteArrayInputStream(baos.toByteArray())),
                isWs = true,
            )
            assertEquals(FrameCodec.FRAME_JPEG, kind)
            assertArrayEquals(payload, decoded)
        }
    }

    @Test
    fun webSocketSkipsPingAndThrowsOnClose() {
        val baos = ByteArrayOutputStream()
        val out = DataOutputStream(baos)
        // Server->Client unmasked Ping (opcode 0x09, len 2, "hi")
        out.writeByte(0x89)
        out.writeByte(2)
        out.writeBytes("hi")
        // Followed by Binary frame (opcode 0x02, len 3, [FRAME_PTR, 0x01, 0x02])
        out.writeByte(0x82)
        out.writeByte(3)
        out.writeByte(FrameCodec.FRAME_PTR.toInt())
        out.writeByte(0x01)
        out.writeByte(0x02)
        // Followed by Close frame (opcode 0x08, len 0)
        out.writeByte(0x88)
        out.writeByte(0)

        val dis = DataInputStream(ByteArrayInputStream(baos.toByteArray()))
        val (kind, body) = FrameCodec.readFrame(dis, isWs = true)
        assertEquals(FrameCodec.FRAME_PTR, kind)
        assertArrayEquals(byteArrayOf(0x01, 0x02), body)

        var threwEof = false
        try {
            FrameCodec.readFrame(dis, isWs = true)
        } catch (_: EOFException) {
            threwEof = true
        }
        assertTrue(threwEof)
    }

    @Test(expected = IllegalStateException::class)
    fun rejectsOversizedRawFrame() {
        val baos = ByteArrayOutputStream()
        val out = DataOutputStream(baos)
        out.writeByte(FrameCodec.FRAME_JSON.toInt())
        out.writeInt(32 * 1024 * 1024) // > 16 MB cap
        FrameCodec.readFrame(DataInputStream(ByteArrayInputStream(baos.toByteArray())), isWs = false)
    }

    @Test
    fun buildBoundPayloadMatchesRustWireFormat() {
        val nonce = ByteArray(32) { 0xAB.toByte() }
        val payload = FrameCodec.buildBoundPayload(
            "RUST-REMOTE-STEPUP-V1|",
            nonce,
            "AA:BB",
            "media",
            "123456",
        )
        val prefix = "RUST-REMOTE-STEPUP-V1|".toByteArray(Charsets.UTF_8)
        val suffix = "|AA:BB|media|123456".toByteArray(Charsets.UTF_8)
        assertEquals(prefix.size + 32 + suffix.size, payload.size)
        assertArrayEquals(prefix, payload.copyOfRange(0, prefix.size))
        assertArrayEquals(nonce, payload.copyOfRange(prefix.size, prefix.size + 32))
        assertArrayEquals(suffix, payload.copyOfRange(prefix.size + 32, payload.size))
    }
}
