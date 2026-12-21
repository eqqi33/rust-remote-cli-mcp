use std::collections::VecDeque;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use flate2::{Compress, Compression, FlushCompress};
use rand::RngCore;
use rustls::{ServerConfig, ServerConnection, StreamOwned};

use crate::domain::registry::PersistedState;
use crate::domain::security::{RateLimiter, generate_otp, push_audit};
use crate::domain::totp::TotpVerifier;
use crate::infra::platform::capture::ScreenCapturer;
use crate::infra::platform::input::InputState;
use crate::protocol::vnc_des::{ct_eq_16, vnc_des_encrypt_challenge};

const RFB_VERSION: &[u8; 12] = b"RFB 003.008\n";
const SEC_TYPE_VNC_AUTH: u8 = 2;
const SEC_TYPE_VENCRYPT: u8 = 19;
const VENCRYPT_SUBTYPE_X509_VNC: u32 = 261;

const ENC_RAW: i32 = 0;
const ENC_ZLIB: i32 = 6;

const TILE_SIZE: usize = 64;

pub struct SessionConfig {
    pub otp: Arc<Mutex<String>>,
    pub persisted_state: Arc<Mutex<PersistedState>>,
    pub totp_verifier: TotpVerifier,
    pub server_name: String,
    pub tls_config: Arc<ServerConfig>,
    pub allow_compat_vnc: bool,
    pub fps: u32,
    pub scale: f32,
    pub rate_limiter: RateLimiter,
    pub shutdown_flag: Arc<AtomicBool>,
    pub audit_logs: Arc<Mutex<VecDeque<String>>>,
}

enum ClientStream {
    Plain(TcpStream),
    Tls(Box<StreamOwned<ServerConnection, TcpStream>>),
}

impl Read for ClientStream {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Self::Plain(s) => s.read(buf),
            Self::Tls(s) => s.read(buf),
        }
    }
}

impl Write for ClientStream {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match self {
            Self::Plain(s) => s.write(buf),
            Self::Tls(s) => s.write(buf),
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            Self::Plain(s) => s.flush(),
            Self::Tls(s) => s.flush(),
        }
    }
}

impl ClientStream {
    fn set_read_timeout(&mut self, dur: Option<Duration>) -> std::io::Result<()> {
        match self {
            Self::Plain(s) => s.set_read_timeout(dur),
            Self::Tls(s) => s.sock.set_read_timeout(dur),
        }
    }
}

#[derive(Clone, Copy)]
struct PixelFormat {
    bpp: u8,
    big_endian: bool,
    red_max: u16,
    green_max: u16,
    blue_max: u16,
    red_shift: u8,
    green_shift: u8,
    blue_shift: u8,
}

impl Default for PixelFormat {
    fn default() -> Self {
        // 32-bit BGRA little-endian (matches Windows GDI DIB directly!)
        Self {
            bpp: 32,
            big_endian: false,
            red_max: 255,
            green_max: 255,
            blue_max: 255,
            red_shift: 16,
            green_shift: 8,
            blue_shift: 0,
        }
    }
}

pub fn handle_client(
    mut tcp: TcpStream,
    peer: SocketAddr,
    cfg: &SessionConfig,
) -> Result<(), String> {
    // Windows inherits non-blocking mode from TcpListener; switch accepted client socket to blocking!
    tcp.set_nonblocking(false)
        .map_err(|e| format!("set_nonblocking(false): {e}"))?;
    let _ = tcp.set_nodelay(true);
    let _ = tcp.set_read_timeout(Some(Duration::from_secs(15)));
    let _ = tcp.set_write_timeout(Some(Duration::from_secs(15)));

    let now = Instant::now();
    if cfg.rate_limiter.is_banned(peer.ip(), now) {
        push_audit(&cfg.audit_logs, &format!("REJECTED banned IP {peer}"));
        return Err("IP temporarily banned".to_string());
    }

    // 1. ProtocolVersion handshake
    tcp.write_all(RFB_VERSION)
        .map_err(|e| format!("write RFB version: {e}"))?;
    let mut client_ver = [0u8; 12];
    tcp.read_exact(&mut client_ver)
        .map_err(|e| format!("read client RFB version: {e}"))?;
    if !client_ver.starts_with(b"RFB ") {
        return Err("Invalid RFB client greeting".to_string());
    }

    // 2. Security Type negotiation (VeNCrypt X509Vnc TLS 1.3 primary)
    let mut sec_types = vec![SEC_TYPE_VENCRYPT];
    if cfg.allow_compat_vnc {
        sec_types.push(SEC_TYPE_VNC_AUTH);
    }
    let mut offer = Vec::with_capacity(1 + sec_types.len());
    offer.push(sec_types.len() as u8);
    offer.extend_from_slice(&sec_types);
    tcp.write_all(&offer)
        .map_err(|e| format!("write security types: {e}"))?;

    let mut chosen = [0u8; 1];
    tcp.read_exact(&mut chosen)
        .map_err(|e| format!("read chosen security type: {e}"))?;

    let mut stream = match chosen[0] {
        SEC_TYPE_VENCRYPT => {
            // VeNCrypt 0.2 negotiation
            tcp.write_all(&[0, 2])
                .map_err(|e| format!("write VeNCrypt version: {e}"))?;
            let mut c_ver = [0u8; 2];
            tcp.read_exact(&mut c_ver)
                .map_err(|e| format!("read client VeNCrypt version: {e}"))?;
            if c_ver[0] != 0 || c_ver[1] < 2 {
                let _ = tcp.write_all(&[1]); // reject version
                return Err("Unsupported VeNCrypt version".to_string());
            }
            tcp.write_all(&[0])
                .map_err(|e| format!("write VeNCrypt version ok: {e}"))?;

            // Offer X509Vnc (261) only
            let mut sub_offer = [0u8; 5];
            sub_offer[0] = 1;
            sub_offer[1..5].copy_from_slice(&VENCRYPT_SUBTYPE_X509_VNC.to_be_bytes());
            tcp.write_all(&sub_offer)
                .map_err(|e| format!("write VeNCrypt subtypes: {e}"))?;

            let mut sub_chosen = [0u8; 4];
            tcp.read_exact(&mut sub_chosen)
                .map_err(|e| format!("read chosen VeNCrypt subtype: {e}"))?;
            let subtype = u32::from_be_bytes(sub_chosen);
            if subtype != VENCRYPT_SUBTYPE_X509_VNC {
                let _ = tcp.write_all(&[0]); // 0 = failed
                return Err(format!("Unsupported VeNCrypt subtype {subtype}"));
            }
            tcp.write_all(&[1])
                .map_err(|e| format!("write VeNCrypt ack: {e}"))?;

            // Upgrade socket to TLS 1.3 via rustls
            let conn = ServerConnection::new(Arc::clone(&cfg.tls_config))
                .map_err(|e| format!("rustls ServerConnection: {e}"))?;
            let mut tls_stream = StreamOwned::new(conn, tcp);
            while tls_stream.conn.is_handshaking() {
                tls_stream
                    .conn
                    .complete_io(&mut tls_stream.sock)
                    .map_err(|e| format!("TLS handshake failed: {e}"))?;
            }
            push_audit(
                &cfg.audit_logs,
                &format!("TLS established with {peer} (VeNCrypt X509Vnc)"),
            );
            ClientStream::Tls(Box::new(tls_stream))
        }
        SEC_TYPE_VNC_AUTH if cfg.allow_compat_vnc => {
            push_audit(
                &cfg.audit_logs,
                &format!("WARN: Plaintext VNC Auth negotiated with {peer} (--compat-vnc)"),
            );
            ClientStream::Plain(tcp)
        }
        other => {
            send_sec_fail(&mut tcp, "TLS (VeNCrypt X509Vnc) required");
            return Err(format!("Client selected disallowed security type {other}"));
        }
    };

    // 3. VNC Auth Challenge-Response (16-byte random challenge verified in constant time)
    let mut challenge = [0u8; 16];
    rand::thread_rng().fill_bytes(&mut challenge);
    stream
        .write_all(&challenge)
        .map_err(|e| format!("write VNC challenge: {e}"))?;
    stream.flush().map_err(|e| format!("flush challenge: {e}"))?;

    let mut response = [0u8; 16];
    stream
        .read_exact(&mut response)
        .map_err(|e| format!("read VNC auth response: {e}"))?;

    let current_otp = cfg.otp.lock().unwrap().clone();
    let mut authed = ct_eq_16(
        &response,
        &vnc_des_encrypt_challenge(&current_otp, &challenge),
    );
    let claimed_otp = authed;
    // Also accept live 6-digit RFC 6238 TOTP code (for Play Store AVNC 2FA!)
    if !authed {
        let maybe_secret = cfg.persisted_state.lock().unwrap().totp_secret_b32.clone();
        if let Some(secret) = maybe_secret {
            for candidate in cfg.totp_verifier.current_valid_codes(&secret) {
                if ct_eq_16(&response, &vnc_des_encrypt_challenge(&candidate, &challenge)) {
                    if cfg.totp_verifier.verify_now(&secret, &candidate) {
                        authed = true;
                        break;
                    }
                }
            }
        }
    }
    if !authed {
        let banned = cfg.rate_limiter.record_failure(peer.ip(), Instant::now());
        send_sec_fail(&mut stream, "Invalid OTP password");
        if banned {
            push_audit(
                &cfg.audit_logs,
                &format!("AUTH FAILED + BANNED IP {peer} (max failures)"),
            );
        } else {
            push_audit(&cfg.audit_logs, &format!("AUTH FAILED from {peer}"));
        }
        return Err("Authentication failed".to_string());
    }

    cfg.rate_limiter.record_success(peer.ip());
    if claimed_otp {
        let next_otp = generate_otp();
        *cfg.otp.lock().unwrap() = next_otp.clone();
        push_audit(
            &cfg.audit_logs,
            &format!("VNC session code claimed by {peer} -> rotated: {next_otp}"),
        );
    }
    struct VncDisconnectOtpGuard<'a> {
        otp: &'a Arc<Mutex<String>>,
        audit_logs: &'a Arc<Mutex<VecDeque<String>>>,
    }
    impl Drop for VncDisconnectOtpGuard<'_> {
        fn drop(&mut self) {
            let next_otp = generate_otp();
            *self.otp.lock().unwrap() = next_otp.clone();
            push_audit(
                self.audit_logs,
                &format!("VNC disconnected -> session code auto-rotated: {next_otp}"),
            );
        }
    }
    let _vnc_rotator = VncDisconnectOtpGuard {
        otp: &cfg.otp,
        audit_logs: &cfg.audit_logs,
    };
    // SecurityResult: 0 = OK
    stream
        .write_all(&0u32.to_be_bytes())
        .map_err(|e| format!("write SecurityResult OK: {e}"))?;
    stream.flush().map_err(|e| format!("flush auth ok: {e}"))?;
    push_audit(
        &cfg.audit_logs,
        &format!("AUTH SUCCESS from {peer} — remote session active"),
    );

    // 4. ClientInit (1 byte shared-flag)
    let mut shared = [0u8; 1];
    stream
        .read_exact(&mut shared)
        .map_err(|e| format!("read ClientInit: {e}"))?;

    // 5. ServerInit
    let mut capturer = ScreenCapturer::new(cfg.scale);
    let (fb_w, fb_h, _, _) = capturer.dimensions();
    let default_pf = PixelFormat::default();

    let mut init_msg = Vec::with_capacity(24 + cfg.server_name.len());
    init_msg.extend_from_slice(&fb_w.to_be_bytes());
    init_msg.extend_from_slice(&fb_h.to_be_bytes());
    init_msg.push(default_pf.bpp);
    init_msg.push(24); // depth
    init_msg.push(0); // little-endian
    init_msg.push(1); // true-color
    init_msg.extend_from_slice(&default_pf.red_max.to_be_bytes());
    init_msg.extend_from_slice(&default_pf.green_max.to_be_bytes());
    init_msg.extend_from_slice(&default_pf.blue_max.to_be_bytes());
    init_msg.push(default_pf.red_shift);
    init_msg.push(default_pf.green_shift);
    init_msg.push(default_pf.blue_shift);
    init_msg.extend_from_slice(&[0, 0, 0]); // padding
    let name_bytes = cfg.server_name.as_bytes();
    init_msg.extend_from_slice(&(name_bytes.len() as u32).to_be_bytes());
    init_msg.extend_from_slice(name_bytes);
    stream
        .write_all(&init_msg)
        .map_err(|e| format!("write ServerInit: {e}"))?;
    stream.flush().map_err(|e| format!("flush ServerInit: {e}"))?;

    // 6. Interactive Session Loop
    let _ = stream.set_read_timeout(Some(Duration::from_millis(25)));
    let mut pixel_format = default_pf;
    let mut use_zlib = false;
    let mut zlib_state = Compress::new(Compression::fast(), true);
    let mut input_state = InputState::default();
    let mut prev_frame: Option<Vec<u8>> = None;
    let mut pending_fb_update = false;
    let mut pending_full_refresh = true;
    let frame_interval = Duration::from_millis((1000 / cfg.fps.clamp(4, 30)) as u64);
    let mut last_frame_sent = Instant::now() - frame_interval;
    let mut last_client_activity = Instant::now();
    let session_idle_limit = Duration::from_secs(15 * 60);

    while !cfg.shutdown_flag.load(Ordering::Relaxed) {
        if last_client_activity.elapsed() >= session_idle_limit {
            push_audit(
                &cfg.audit_logs,
                &format!("[VNC] Session idle >15m — disconnecting {peer}"),
            );
            break;
        }
        let mut msg_type = [0u8; 1];
        match stream.read(&mut msg_type) {
            Ok(0) => {
                push_audit(&cfg.audit_logs, &format!("Client {peer} disconnected cleanly"));
                break;
            }
            Ok(_) => {
                last_client_activity = Instant::now();
                // Escalate timeout to 5s while reading the remainder of this RFB message
                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                let parse_res: Result<(), String> = match msg_type[0] {
                    0 => {
                        let mut buf = [0u8; 19];
                        stream
                            .read_exact(&mut buf)
                            .map_err(|e| format!("read SetPixelFormat: {e}"))?;
                        pixel_format = PixelFormat {
                            bpp: buf[3],
                            big_endian: buf[5] != 0,
                            red_max: u16::from_be_bytes([buf[7], buf[8]]),
                            green_max: u16::from_be_bytes([buf[9], buf[10]]),
                            blue_max: u16::from_be_bytes([buf[11], buf[12]]),
                            red_shift: buf[13],
                            green_shift: buf[14],
                            blue_shift: buf[15],
                        };
                        prev_frame = None;
                        pending_full_refresh = true;
                        Ok(())
                    }
                    2 => {
                        let mut hdr = [0u8; 3];
                        stream
                            .read_exact(&mut hdr)
                            .map_err(|e| format!("read SetEncodings hdr: {e}"))?;
                        let count = u16::from_be_bytes([hdr[1], hdr[2]]) as usize;
                        if count > 256 {
                            Err("Too many encodings requested".to_string())
                        } else {
                            let mut enc_buf = vec![0u8; count * 4];
                            stream
                                .read_exact(&mut enc_buf)
                                .map_err(|e| format!("read SetEncodings body: {e}"))?;
                            use_zlib = false;
                            for chunk in enc_buf.chunks_exact(4) {
                                let enc = i32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
                                if enc == ENC_ZLIB {
                                    use_zlib = true;
                                }
                            }
                            Ok(())
                        }
                    }
                    3 => {
                        let mut buf = [0u8; 9];
                        stream
                            .read_exact(&mut buf)
                            .map_err(|e| format!("read FramebufferUpdateRequest: {e}"))?;
                        let incremental = buf[0] != 0;
                        pending_fb_update = true;
                        if !incremental {
                            pending_full_refresh = true;
                        }
                        Ok(())
                    }
                    4 => {
                        let mut buf = [0u8; 7];
                        stream
                            .read_exact(&mut buf)
                            .map_err(|e| format!("read KeyEvent: {e}"))?;
                        let down = buf[0] != 0;
                        let keysym = u32::from_be_bytes([buf[3], buf[4], buf[5], buf[6]]);
                        input_state.handle_key(down, keysym);
                        Ok(())
                    }
                    5 => {
                        let mut buf = [0u8; 5];
                        stream
                            .read_exact(&mut buf)
                            .map_err(|e| format!("read PointerEvent: {e}"))?;
                        let mask = buf[0];
                        let x = u16::from_be_bytes([buf[1], buf[2]]);
                        let y = u16::from_be_bytes([buf[3], buf[4]]);
                        input_state.handle_pointer(mask, x, y, fb_w, fb_h);
                        Ok(())
                    }
                    6 => {
                        let mut hdr = [0u8; 7];
                        stream
                            .read_exact(&mut hdr)
                            .map_err(|e| format!("read ClientCutText hdr: {e}"))?;
                        let mut remaining = u32::from_be_bytes([hdr[3], hdr[4], hdr[5], hdr[6]]) as usize;
                        if remaining > 4 * 1024 * 1024 {
                            Err("ClientCutText exceeds 4MB limit".to_string())
                        } else {
                            let mut chunk = [0u8; 4096];
                            while remaining > 0 {
                                let to_read = remaining.min(chunk.len());
                                stream
                                    .read_exact(&mut chunk[..to_read])
                                    .map_err(|e| format!("drain ClientCutText: {e}"))?;
                                remaining -= to_read;
                            }
                            Ok(())
                        }
                    }
                    other => Err(format!("Unsupported RFB client message type {other}")),
                };
                let _ = stream.set_read_timeout(Some(Duration::from_millis(25)));
                parse_res?;
            }
            Err(e)
                if e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::TimedOut => {}
            Err(e) => return Err(format!("read loop error: {e}")),
        }

        if pending_fb_update && last_frame_sent.elapsed() >= frame_interval {
            if let Ok(frame) = capturer.capture() {
                let sent = send_framebuffer_update(
                    &mut stream,
                    &frame.bgra,
                    prev_frame.as_deref(),
                    frame.width as usize,
                    frame.height as usize,
                    pixel_format,
                    use_zlib,
                    &mut zlib_state,
                    pending_full_refresh,
                )?;
                if sent {
                    prev_frame = Some(frame.bgra);
                    pending_fb_update = false;
                    pending_full_refresh = false;
                    last_frame_sent = Instant::now();
                }
            }
        }
    }

    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn send_framebuffer_update(
    stream: &mut ClientStream,
    bgra: &[u8],
    prev: Option<&[u8]>,
    width: usize,
    height: usize,
    pf: PixelFormat,
    use_zlib: bool,
    zlib_state: &mut Compress,
    full_refresh: bool,
) -> Result<bool, String> {
    let mut dirty_tiles = Vec::new();
    for ty in (0..height).step_by(TILE_SIZE) {
        let th = (height - ty).min(TILE_SIZE);
        for tx in (0..width).step_by(TILE_SIZE) {
            let tw = (width - tx).min(TILE_SIZE);
            let changed = if full_refresh || prev.is_none() {
                true
            } else {
                let p = prev.unwrap();
                tile_differs(bgra, p, width, tx, ty, tw, th)
            };
            if changed {
                dirty_tiles.push((tx, ty, tw, th));
            }
        }
    }

    if dirty_tiles.is_empty() {
        return Ok(false);
    }

    let mut out = Vec::with_capacity(dirty_tiles.len() * 2048);
    // FramebufferUpdate header: type=0, pad=0, num_rects
    out.push(0);
    out.push(0);
    out.extend_from_slice(&(dirty_tiles.len() as u16).to_be_bytes());

    let mut tile_raw = Vec::with_capacity(TILE_SIZE * TILE_SIZE * 4);
    let mut z_out = Vec::with_capacity(TILE_SIZE * TILE_SIZE * 4 + 64);

    for (tx, ty, tw, th) in dirty_tiles {
        tile_raw.clear();
        encode_tile_pixels(bgra, width, tx, ty, tw, th, pf, &mut tile_raw);

        out.extend_from_slice(&(tx as u16).to_be_bytes());
        out.extend_from_slice(&(ty as u16).to_be_bytes());
        out.extend_from_slice(&(tw as u16).to_be_bytes());
        out.extend_from_slice(&(th as u16).to_be_bytes());

        if use_zlib {
            z_out.clear();
            z_out.resize(tile_raw.len() + 64, 0);
            let before_out = zlib_state.total_out();
            let before_in = zlib_state.total_in();
            let mut offset_in = 0usize;
            let mut offset_out = 0usize;
            while offset_in < tile_raw.len() {
                if offset_out + 64 > z_out.len() {
                    z_out.resize(z_out.len() * 2, 0);
                }
                let _ = zlib_state
                    .compress(
                        &tile_raw[offset_in..],
                        &mut z_out[offset_out..],
                        FlushCompress::Sync,
                    )
                    .map_err(|e| format!("zlib compress: {e}"))?;
                offset_in = (zlib_state.total_in() - before_in) as usize;
                offset_out = (zlib_state.total_out() - before_out) as usize;
                if offset_in == tile_raw.len() {
                    break;
                }
            }
            out.extend_from_slice(&ENC_ZLIB.to_be_bytes());
            out.extend_from_slice(&(offset_out as u32).to_be_bytes());
            out.extend_from_slice(&z_out[..offset_out]);
        } else {
            out.extend_from_slice(&ENC_RAW.to_be_bytes());
            out.extend_from_slice(&tile_raw);
        }
    }

    stream
        .write_all(&out)
        .map_err(|e| format!("write FramebufferUpdate: {e}"))?;
    stream
        .flush()
        .map_err(|e| format!("flush FramebufferUpdate: {e}"))?;
    Ok(true)
}

fn tile_differs(
    cur: &[u8],
    prev: &[u8],
    width: usize,
    tx: usize,
    ty: usize,
    tw: usize,
    th: usize,
) -> bool {
    for row in 0..th {
        let off = ((ty + row) * width + tx) * 4;
        let len = tw * 4;
        if cur[off..off + len] != prev[off..off + len] {
            return true;
        }
    }
    false
}

fn encode_tile_pixels(
    bgra: &[u8],
    width: usize,
    tx: usize,
    ty: usize,
    tw: usize,
    th: usize,
    pf: PixelFormat,
    dst: &mut Vec<u8>,
) {
    let fast_bgra32 = pf.bpp == 32
        && !pf.big_endian
        && pf.red_max == 255
        && pf.green_max == 255
        && pf.blue_max == 255
        && pf.red_shift == 16
        && pf.green_shift == 8
        && pf.blue_shift == 0;

    if fast_bgra32 {
        for row in 0..th {
            let off = ((ty + row) * width + tx) * 4;
            dst.extend_from_slice(&bgra[off..off + tw * 4]);
        }
        return;
    }

    for row in 0..th {
        let row_off = ((ty + row) * width + tx) * 4;
        for col in 0..tw {
            let i = row_off + col * 4;
            let b = u32::from(bgra[i]);
            let g = u32::from(bgra[i + 1]);
            let r = u32::from(bgra[i + 2]);
            let rv = (r * u32::from(pf.red_max) + 127) / 255;
            let gv = (g * u32::from(pf.green_max) + 127) / 255;
            let bv = (b * u32::from(pf.blue_max) + 127) / 255;
            let pixel = (rv << pf.red_shift) | (gv << pf.green_shift) | (bv << pf.blue_shift);

            match pf.bpp {
                32 => {
                    if pf.big_endian {
                        dst.extend_from_slice(&pixel.to_be_bytes());
                    } else {
                        dst.extend_from_slice(&pixel.to_le_bytes());
                    }
                }
                16 => {
                    let p16 = pixel as u16;
                    if pf.big_endian {
                        dst.extend_from_slice(&p16.to_be_bytes());
                    } else {
                        dst.extend_from_slice(&p16.to_le_bytes());
                    }
                }
                _ => dst.push(pixel as u8),
            }
        }
    }
}

fn send_sec_fail<W: Write>(w: &mut W, reason: &str) {
    let _ = w.write_all(&1u32.to_be_bytes());
    let b = reason.as_bytes();
    let _ = w.write_all(&(b.len() as u32).to_be_bytes());
    let _ = w.write_all(b);
    let _ = w.flush();
}
