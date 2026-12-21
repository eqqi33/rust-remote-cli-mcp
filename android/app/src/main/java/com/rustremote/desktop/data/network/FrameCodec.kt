package com.rustremote.desktop.data.network

import java.io.ByteArrayOutputStream
import java.io.DataInputStream
import java.io.DataOutputStream
import java.io.EOFException
import java.security.SecureRandom

object FrameCodec {
    const val FRAME_JPEG: Byte = 0x01
    const val FRAME_JSON: Byte = 0x02
    const val FRAME_TILE: Byte = 0x03
    const val FRAME_PTR: Byte = 0x04
    const val FRAME_AUDIO: Byte = 0x05
    const val FRAME_CAMERA: Byte = 0x06
    const val FRAME_MIC: Byte = 0x07

    private val wsRng = SecureRandom()

    /**
     * Builds domain-separated Ed25519 bound payload `<prefix><nonce>|<tlsFp>|<part1>|...`
     * shared across Enroll, Auth V2, and Step-Up 2FA.
     */
    fun buildBoundPayload(
        prefix: String,
        nonce: ByteArray,
        tlsFp: String,
        vararg parts: String,
    ): ByteArray = ByteArrayOutputStream().apply {
        write(prefix.toByteArray(Charsets.UTF_8))
        write(nonce)
        write('|'.code)
        write(tlsFp.toByteArray(Charsets.UTF_8))
        for (part in parts) {
            write('|'.code)
            write(part.toByteArray(Charsets.UTF_8))
        }
    }.toByteArray()

    fun writeFrame(
        out: DataOutputStream,
        kind: Byte,
        payload: ByteArray,
        isWs: Boolean = false,
    ) {
        if (!isWs) {
            out.writeByte(kind.toInt())
            out.writeInt(payload.size)
            out.write(payload)
            out.flush()
            return
        }
        val totalLen = 1 + payload.size
        val mask = ByteArray(4).also { wsRng.nextBytes(it) }
        out.writeByte(0x82) // FIN + Binary opcode
        when {
            totalLen < 126 -> out.writeByte(0x80 or totalLen)
            totalLen <= 65535 -> {
                out.writeByte(0x80 or 126)
                out.writeShort(totalLen)
            }
            else -> {
                out.writeByte(0x80 or 127)
                out.writeLong(totalLen.toLong())
            }
        }
        out.write(mask)
        val masked = ByteArray(totalLen)
        masked[0] = (kind.toInt() xor mask[0].toInt()).toByte()
        for (i in payload.indices) {
            masked[i + 1] = (payload[i].toInt() xor mask[(i + 1) and 3].toInt()).toByte()
        }
        out.write(masked)
        out.flush()
    }

    fun readFrame(input: DataInputStream, isWs: Boolean = false): Pair<Byte, ByteArray> {
        if (!isWs) {
            val kind = input.readByte()
            val len = input.readInt()
            if (len < 0 || len > 16 * 1024 * 1024) {
                throw IllegalStateException("Frame size out of bounds: $len")
            }
            val buf = ByteArray(len)
            input.readFully(buf)
            return kind to buf
        }
        while (true) {
            val b0 = input.readUnsignedByte()
            val opcode = b0 and 0x0F
            val b1 = input.readUnsignedByte()
            val masked = (b1 and 0x80) != 0
            var len = (b1 and 0x7F).toLong()
            if (len == 126L) {
                len = input.readUnsignedShort().toLong()
            } else if (len == 127L) {
                len = input.readLong()
            }
            if (len < 0L || len > 16L * 1024L * 1024L) {
                throw IllegalStateException("WebSocket frame size out of bounds: $len")
            }
            val mask = if (masked) ByteArray(4).also { input.readFully(it) } else null
            val body = ByteArray(len.toInt())
            if (body.isNotEmpty()) {
                input.readFully(body)
                if (mask != null) {
                    for (i in body.indices) {
                        body[i] = (body[i].toInt() xor mask[i and 3].toInt()).toByte()
                    }
                }
            }
            when (opcode) {
                0x08 -> throw EOFException("WebSocket closed by server")
                0x09, 0x0A -> continue // Ping/Pong control frame
                else -> {
                    if (body.isEmpty()) throw IllegalStateException("Empty WebSocket frame")
                    return body[0] to body.copyOfRange(1, body.size)
                }
            }
        }
    }
}
