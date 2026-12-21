use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use rustls::{ServerConfig, ServerConnection, StreamOwned};
use serde_json::Value;

/// Binary framing over TLS 1.3:
/// `[kind: u8][len: u32 big-endian][payload: len bytes]`
/// - `0x01`: Server -> Client full JPEG video frame
/// - `0x02`: Bidirectional UTF-8 JSON control/input/clipboard/file message
/// - `0x03`: Server -> Client dirty-region delta JPEG tile (`[x:u16][y:u16][w:u16][h:u16][jpeg...]`)
/// - `0x04`: Client -> Server compact 5-byte binary pointer (`[mask:u8][x:u16 BE][y:u16 BE]`)
/// - `0x05`: Server -> Client laptop system audio (16 kHz mono 16-bit PCM)
/// - `0x06`: Server -> Client laptop webcam JPEG frame (RAM-only, Step-Up 2FA gated)
/// - `0x07`: Client -> Server Android mic PCM16 -> laptop speaker (Step-Up 2FA gated)
pub const FRAME_JPEG: u8 = 0x01;
pub const FRAME_JSON: u8 = 0x02;
pub const FRAME_TILE: u8 = 0x03;
pub const FRAME_PTR: u8 = 0x04;
pub const FRAME_AUDIO: u8 = 0x05;
pub const FRAME_CAMERA: u8 = 0x06;
pub const FRAME_MIC: u8 = 0x07;
pub const MAX_CONTROL_LEN: usize = 128 * 1024;

pub enum ClientTransport {
    Tls(StreamOwned<ServerConnection, TcpStream>),
    Ws(TcpStream),
}

impl ClientTransport {
    pub fn accept(
        mut tcp: TcpStream,
        peer: SocketAddr,
        tls_config: Arc<ServerConfig>,
    ) -> Result<Self, String> {
        let mut first = [0u8; 1];
        tcp.peek(&mut first)
            .map_err(|e| format!("peek first byte: {e}"))?;
        // Loopback HTTP WebSocket upgrade from local tunnel (e.g. cloudflared/serveo/tunnl.gg)
        if first[0] == b'G' && peer.ip().is_loopback() {
            ws_server_handshake(&mut tcp)?;
            return Ok(Self::Ws(tcp));
        }
        let conn = ServerConnection::new(tls_config)
            .map_err(|e| format!("TLS ServerConnection: {e}"))?;
        let mut tls = StreamOwned::new(conn, tcp);
        while tls.conn.is_handshaking() {
            tls.conn
                .complete_io(&mut tls.sock)
                .map_err(|e| format!("Android TLS handshake: {e}"))?;
        }
        Ok(Self::Tls(tls))
    }

    pub fn set_read_timeout(&mut self, timeout: Option<Duration>) {
        match self {
            Self::Tls(t) => {
                let _ = t.sock.set_read_timeout(timeout);
            }
            Self::Ws(s) => {
                let _ = s.set_read_timeout(timeout);
            }
        }
    }

    pub fn write_frame(&mut self, kind: u8, payload: &[u8]) -> Result<(), String> {
        match self {
            Self::Tls(t) => {
                let mut hdr = [0u8; 5];
                hdr[0] = kind;
                hdr[1..5].copy_from_slice(&(payload.len() as u32).to_be_bytes());
                t.write_all(&hdr).map_err(|e| format!("write hdr: {e}"))?;
                t.write_all(payload)
                    .map_err(|e| format!("write payload: {e}"))?;
                t.flush().map_err(|e| format!("flush: {e}"))?;
                Ok(())
            }
            Self::Ws(s) => {
                let mut msg = Vec::with_capacity(1 + payload.len());
                msg.push(kind);
                msg.extend_from_slice(payload);
                ws_write_binary(s, 0x02, &msg)
            }
        }
    }

    pub fn write_json(&mut self, value: &Value) -> Result<(), String> {
        self.write_frame(FRAME_JSON, value.to_string().as_bytes())
    }

    pub fn read_frame(&mut self) -> Result<(u8, Vec<u8>), String> {
        match self {
            Self::Tls(t) => {
                let mut hdr = [0u8; 5];
                t.read_exact(&mut hdr)
                    .map_err(|e| format!("read hdr: {e}"))?;
                let kind = hdr[0];
                let len = u32::from_be_bytes([hdr[1], hdr[2], hdr[3], hdr[4]]) as usize;
                if len > MAX_CONTROL_LEN {
                    return Err(format!("Control frame too large ({len} bytes)"));
                }
                let mut buf = vec![0u8; len];
                t.read_exact(&mut buf)
                    .map_err(|e| format!("read body: {e}"))?;
                Ok((kind, buf))
            }
            Self::Ws(s) => ws_read_message(s, false)?.ok_or_else(|| "WebSocket EOF".to_string()),
        }
    }

    pub fn try_read_frame(&mut self) -> Result<Option<(u8, Vec<u8>)>, String> {
        match self {
            Self::Ws(s) => ws_read_message(s, true),
            Self::Tls(tls) => {
                let mut first = [0u8; 1];
                match tls.read(&mut first) {
                    Ok(0) => Err("Android client disconnected".to_string()),
                    Ok(_) => {
                        // Escalate read timeout to 5s while finishing an already-started frame
                        let _ = tls.sock.set_read_timeout(Some(Duration::from_secs(5)));
                        let mut rest = [0u8; 4];
                        let res = (|| -> Result<(u8, Vec<u8>), String> {
                            tls.read_exact(&mut rest)
                                .map_err(|e| format!("read len: {e}"))?;
                            let len = u32::from_be_bytes(rest) as usize;
                            if len > MAX_CONTROL_LEN {
                                return Err(format!("Control frame too large ({len} bytes)"));
                            }
                            let mut buf = vec![0u8; len];
                            tls.read_exact(&mut buf)
                                .map_err(|e| format!("read body: {e}"))?;
                            Ok((first[0], buf))
                        })();
                        let _ = tls.sock.set_read_timeout(Some(Duration::from_millis(2)));
                        res.map(Some)
                    }
                    Err(e)
                        if e.kind() == std::io::ErrorKind::WouldBlock
                            || e.kind() == std::io::ErrorKind::TimedOut =>
                    {
                        Ok(None)
                    }
                    Err(e) => Err(format!("read error: {e}")),
                }
            }
        }
    }
}

fn ws_server_handshake(tcp: &mut TcpStream) -> Result<(), String> {
    let mut req = Vec::with_capacity(1024);
    let mut chunk = [0u8; 256];
    while !req.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = tcp.read(&mut chunk).map_err(|e| format!("ws req read: {e}"))?;
        if n == 0 {
            return Err("EOF during WebSocket handshake".to_string());
        }
        req.extend_from_slice(&chunk[..n]);
        if req.len() > 8192 {
            return Err("WebSocket HTTP header too large".to_string());
        }
    }
    let header_str = String::from_utf8_lossy(&req);
    let mut ws_key = None;
    for line in header_str.lines() {
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case("sec-websocket-key") {
                ws_key = Some(v.trim().to_string());
                break;
            }
        }
    }
    let key = ws_key.ok_or_else(|| "Missing Sec-WebSocket-Key".to_string())?;
    let concat = format!("{key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11");
    let digest = ring::digest::digest(
        &ring::digest::SHA1_FOR_LEGACY_USE_ONLY,
        concat.as_bytes(),
    );
    let accept_b64 = B64.encode(digest.as_ref());
    let resp = format!(
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept_b64}\r\n\r\n"
    );
    tcp.write_all(resp.as_bytes())
        .map_err(|e| format!("ws handshake write: {e}"))?;
    tcp.flush().map_err(|e| format!("ws handshake flush: {e}"))?;
    Ok(())
}

fn ws_write_binary(s: &mut TcpStream, opcode: u8, payload: &[u8]) -> Result<(), String> {
    let mut hdr = Vec::with_capacity(10);
    hdr.push(0x80 | (opcode & 0x0F));
    let len = payload.len();
    if len < 126 {
        hdr.push(len as u8);
    } else if len <= 65535 {
        hdr.push(126);
        hdr.extend_from_slice(&(len as u16).to_be_bytes());
    } else {
        hdr.push(127);
        hdr.extend_from_slice(&(len as u64).to_be_bytes());
    }
    s.write_all(&hdr).map_err(|e| format!("ws write hdr: {e}"))?;
    if !payload.is_empty() {
        s.write_all(payload)
            .map_err(|e| format!("ws write payload: {e}"))?;
    }
    s.flush().map_err(|e| format!("ws flush: {e}"))?;
    Ok(())
}

fn ws_read_message(
    s: &mut TcpStream,
    nonblocking_poll: bool,
) -> Result<Option<(u8, Vec<u8>)>, String> {
    loop {
        let mut b0 = [0u8; 1];
        match s.read(&mut b0) {
            Ok(0) => return Err("Android WebSocket disconnected".to_string()),
            Ok(_) => {}
            Err(e)
                if nonblocking_poll
                    && (e.kind() == std::io::ErrorKind::WouldBlock
                        || e.kind() == std::io::ErrorKind::TimedOut) =>
            {
                return Ok(None);
            }
            Err(e) => return Err(format!("ws read b0: {e}")),
        }
        if nonblocking_poll {
            let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
        }
        let res = (|| -> Result<(u8, Vec<u8>), String> {
            let opcode = b0[0] & 0x0F;
            let mut b1 = [0u8; 1];
            s.read_exact(&mut b1).map_err(|e| format!("ws read b1: {e}"))?;
            let masked = (b1[0] & 0x80) != 0;
            let mut len = (b1[0] & 0x7F) as usize;
            if len == 126 {
                let mut ext = [0u8; 2];
                s.read_exact(&mut ext)
                    .map_err(|e| format!("ws len16: {e}"))?;
                len = u16::from_be_bytes(ext) as usize;
            } else if len == 127 {
                let mut ext = [0u8; 8];
                s.read_exact(&mut ext)
                    .map_err(|e| format!("ws len64: {e}"))?;
                len = u64::from_be_bytes(ext) as usize;
            }
            if len > MAX_CONTROL_LEN + 1 {
                return Err(format!("WebSocket frame too large ({len} bytes)"));
            }
            let mut mask_key = [0u8; 4];
            if masked {
                s.read_exact(&mut mask_key)
                    .map_err(|e| format!("ws mask: {e}"))?;
            }
            let mut body = vec![0u8; len];
            if len > 0 {
                s.read_exact(&mut body)
                    .map_err(|e| format!("ws body: {e}"))?;
                if masked {
                    for (i, byte) in body.iter_mut().enumerate() {
                        *byte ^= mask_key[i & 3];
                    }
                }
            }
            Ok((opcode, body))
        })();
        if nonblocking_poll {
            let _ = s.set_read_timeout(Some(Duration::from_millis(2)));
        }
        let (opcode, body) = res?;
        match opcode {
            0x08 => return Err("Android WebSocket closed".to_string()),
            0x09 => {
                let _ = ws_write_binary(s, 0x0A, &body);
                continue;
            }
            0x0A => continue,
            _ => {
                if body.is_empty() {
                    return Err("Empty WebSocket app frame".to_string());
                }
                return Ok(Some((body[0], body[1..].to_vec())));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::thread;

    use crate::domain::security::build_ephemeral_tls_config;

    fn send_masked_ws_frame(sock: &mut TcpStream, opcode: u8, payload: &[u8]) {
        let mask = [0x37u8, 0xFA, 0x21, 0x3D];
        let mut out = vec![0x80 | (opcode & 0x0F)];
        let len = payload.len();
        if len < 126 {
            out.push(0x80 | (len as u8));
        } else {
            out.push(0x80 | 126);
            out.extend_from_slice(&(len as u16).to_be_bytes());
        }
        out.extend_from_slice(&mask);
        for (i, b) in payload.iter().enumerate() {
            out.push(b ^ mask[i & 3]);
        }
        sock.write_all(&out).unwrap();
        sock.flush().unwrap();
    }

    #[test]
    fn websocket_loopback_handshake_ping_pong_and_framing_roundtrip() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let (tls_cfg, _) = build_ephemeral_tls_config("ws-test").unwrap();

        let server_thread = thread::spawn(move || {
            let (tcp, peer) = listener.accept().unwrap();
            let mut tr = ClientTransport::accept(tcp, peer, tls_cfg).unwrap();
            tr.write_json(&serde_json::json!({"type": "hello", "ok": true}))
                .unwrap();
            let (kind, body) = tr.read_frame().unwrap();
            assert_eq!(kind, FRAME_JSON);
            assert_eq!(body, br#"{"type":"ping"}"#);
            // Subsequent close frame should return Err
            assert!(tr.read_frame().is_err());
        });

        let mut client = TcpStream::connect(addr).unwrap();
        client
            .write_all(
                b"GET / HTTP/1.1\r\nHost: 127.0.0.1\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n",
            )
            .unwrap();
        let mut resp_buf = [0u8; 512];
        let n = client.read(&mut resp_buf).unwrap();
        let resp = String::from_utf8_lossy(&resp_buf[..n]);
        assert!(resp.contains("101 Switching Protocols"));
        assert!(resp.contains("s3pPLMBiTxaQ9kYGzzhZRbK+xOo="));

        // Read server binary frame reliably using read_exact over loopback TCP
        let hdr_end = resp_buf[..n]
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .unwrap()
            + 4;
        let mut tail = resp_buf[hdr_end..n].to_vec();
        while tail.len() < 2 {
            let mut b = [0u8; 1];
            client.read_exact(&mut b).unwrap();
            tail.push(b[0]);
        }
        assert_eq!(tail[0], 0x82); // FIN + binary
        let payload_len = (tail[1] & 0x7F) as usize;
        while tail.len() < 2 + payload_len {
            let mut more = vec![0u8; (2 + payload_len) - tail.len()];
            let m = client.read(&mut more).unwrap();
            assert!(m > 0);
            tail.extend_from_slice(&more[..m]);
        }
        assert_eq!(tail[2], FRAME_JSON);
        let json_str = std::str::from_utf8(&tail[3..2 + payload_len]).unwrap();
        assert!(json_str.contains("\"hello\""));

        // Send WS Ping (0x09) then JSON app frame then Close (0x08)
        send_masked_ws_frame(&mut client, 0x09, b"hi");
        let mut app = vec![FRAME_JSON];
        app.extend_from_slice(br#"{"type":"ping"}"#);
        send_masked_ws_frame(&mut client, 0x02, &app);
        send_masked_ws_frame(&mut client, 0x08, &[]);

        server_thread.join().unwrap();
    }
}
