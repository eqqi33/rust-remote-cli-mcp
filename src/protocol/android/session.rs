use std::collections::VecDeque;
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rand::RngCore;
use rustls::ServerConfig;
use serde::Deserialize;
use serde_json::json;

use crate::domain::registry::{PendingEnrollment, PersistedState};
use crate::domain::security::{RateLimiter, push_audit};
use crate::domain::totp::TotpVerifier;
use crate::infra::platform::capture::ScreenCapturer;
use crate::infra::platform::clipboard;
use crate::infra::platform::input::InputState;
use crate::protocol::android::auth::{
    DisconnectOtpGuard, HandshakeOutcome, authenticate_or_enroll, verify_step_up,
};
use crate::protocol::android::files::FileTransferSession;
use crate::protocol::android::media_session::MediaSession;
use crate::protocol::android::transport::{ClientTransport, FRAME_JSON, FRAME_MIC, FRAME_PTR};
use crate::protocol::android::video::VideoEncoder;

pub struct AndroidSessionConfig {
    pub hostname: String,
    pub tls_sha256_fp: String,
    pub otp: Arc<Mutex<String>>,
    pub state_path: PathBuf,
    pub persisted_state: Arc<Mutex<PersistedState>>,
    pub pending_enrollment: Arc<Mutex<Option<PendingEnrollment>>>,
    pub totp_verifier: TotpVerifier,
    pub tls_config: Arc<ServerConfig>,
    pub fps: u32,
    pub scale: f32,
    pub jpeg_quality: u8,
    pub rate_limiter: RateLimiter,
    pub shutdown_flag: Arc<AtomicBool>,
    pub audit_logs: Arc<Mutex<VecDeque<String>>>,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMsg {
    Enroll {
        enroll_token: String,
        device_id: String,
        device_name: String,
        ed25519_pubkey_b64: String,
        signature_b64: String,
        totp_code: String,
    },
    Auth {
        device_id: String,
        signature_b64: String,
        totp_code: String,
        #[serde(default)]
        session_code: String,
    },
    Pointer {
        mask: u8,
        x: u16,
        y: u16,
    },
    Key {
        down: bool,
        keysym: u32,
    },
    Text {
        value: String,
    },
    Shortcut {
        name: String,
    },
    StreamConfig {
        scale: f32,
        quality: u8,
        fps: u32,
    },
    ClipboardSet {
        text: String,
    },
    ClipboardGet,
    FileList {
        path: Option<String>,
    },
    FileDownloadReq {
        path: String,
    },
    FileUploadStart {
        transfer_id: String,
        name: String,
        size: u64,
    },
    FileUploadChunk {
        transfer_id: String,
        data_b64: String,
    },
    FileUploadEnd {
        transfer_id: String,
    },
    AudioToggle {
        enabled: bool,
    },
    StepUpAuth {
        feature: String,
        totp_code: String,
        signature_b64: String,
    },
    CameraStop,
    TalkbackStop,
    Ping,
}

pub fn handle_android_client(
    tcp: TcpStream,
    peer: SocketAddr,
    cfg: &AndroidSessionConfig,
) -> Result<(), String> {
    // Windows inherits non-blocking mode from TcpListener; switch accepted client socket to blocking!
    tcp.set_nonblocking(false)
        .map_err(|e| format!("set_nonblocking(false): {e}"))?;
    let _ = tcp.set_nodelay(true);
    let _ = tcp.set_read_timeout(Some(Duration::from_secs(15)));
    let _ = tcp.set_write_timeout(Some(Duration::from_secs(15)));

    if cfg.rate_limiter.is_banned(peer.ip(), Instant::now()) {
        push_audit(&cfg.audit_logs, &format!("[Android] REJECTED banned {peer}"));
        return Err("IP temporarily banned".to_string());
    }

    let mut tls = ClientTransport::accept(tcp, peer, Arc::clone(&cfg.tls_config))?;

    // Send 32-byte authentication challenge immediately
    let mut nonce = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut nonce);
    let challenge_msg = json!({
        "type": "challenge",
        "nonce_b64": base64::Engine::encode(&base64::engine::general_purpose::STANDARD, nonce),
        "tls_sha256": cfg.tls_sha256_fp,
        "host": cfg.hostname,
        "version": env!("CARGO_PKG_VERSION"),
    });
    tls.write_json(&challenge_msg)?;

    let active_device_id = match authenticate_or_enroll(&mut tls, peer, &nonce, cfg)? {
        HandshakeOutcome::Enrolled => return Ok(()),
        HandshakeOutcome::Authenticated(id) => id,
    };

    // Ensure session code is rotated on disconnect (normal exit, timeout, or error)
    let _disconnect_rotator = DisconnectOtpGuard {
        otp: &cfg.otp,
        audit_logs: &cfg.audit_logs,
    };

    let mut capturer = ScreenCapturer::new(cfg.scale);
    let (mut fb_w, mut fb_h, _, _) = capturer.dimensions();
    let (allow_cam_flag, allow_tb_flag) = {
        let st = cfg.persisted_state.lock().unwrap();
        (st.allow_camera, st.allow_talkback)
    };
    tls.write_json(&json!({
        "type": "auth_ok",
        "width": fb_w,
        "height": fb_h,
        "host": cfg.hostname,
        "allow_camera": allow_cam_flag,
        "allow_talkback": allow_tb_flag,
    }))?;

    tls.set_read_timeout(Some(Duration::from_millis(2)));
    let mut input_state = InputState::default();
    let mut active_fps = cfg.fps.clamp(4, 30);
    let mut active_quality = cfg.jpeg_quality.clamp(25, 90);
    let mut frame_interval = Duration::from_millis((1000 / active_fps) as u64);
    let mut last_frame = Instant::now() - frame_interval;
    let mut last_client_input = Instant::now();
    let mut last_revocation_check = Instant::now();
    let mut last_wire_activity = Instant::now();
    let mut last_clipboard_poll = Instant::now();
    let mut last_clipboard = clipboard::get_clipboard_text().unwrap_or_default();
    let mut files = FileTransferSession::default();
    let mut media_session = MediaSession::default();
    let mut video = VideoEncoder::default();
    let session_idle_limit = Duration::from_secs(15 * 60);

    while !cfg.shutdown_flag.load(Ordering::Relaxed) {
        if last_client_input.elapsed() >= session_idle_limit {
            push_audit(
                &cfg.audit_logs,
                &format!("[Android] Session idle >15m — disconnecting {peer}"),
            );
            break;
        }
        if last_revocation_check.elapsed() >= Duration::from_secs(5) {
            last_revocation_check = Instant::now();
            let still_trusted = cfg
                .persisted_state
                .lock()
                .unwrap()
                .trusted_devices
                .iter()
                .any(|d| d.device_id == active_device_id);
            if !still_trusted {
                push_audit(
                    &cfg.audit_logs,
                    &format!("[Android] Device '{active_device_id}' REVOKED live — disconnecting {peer}"),
                );
                let _ = tls.write_frame(
                    FRAME_JSON,
                    br#"{"type":"error","message":"Device access revoked by host"}"#,
                );
                break;
            }
        }

        // 1. Drain up to 32 queued Android frames per tick, coalescing pure-move pointer events
        let mut pending_move: Option<(u8, u16, u16)> = None;
        let mut had_pointer_input = false;
        for _ in 0..32 {
            match tls.try_read_frame() {
                Ok(Some((FRAME_PTR, bytes))) if bytes.len() == 5 => {
                    last_client_input = Instant::now();
                    had_pointer_input = true;
                    let mask = bytes[0];
                    let x = u16::from_be_bytes([bytes[1], bytes[2]]);
                    let y = u16::from_be_bytes([bytes[3], bytes[4]]);
                    coalesce_pointer(&mut pending_move, &mut input_state, mask, x, y, fb_w, fb_h);
                }
                Ok(Some((FRAME_MIC, bytes))) => {
                    last_client_input = Instant::now();
                    media_session.feed_mic_pcm(&bytes);
                }
                Ok(Some((FRAME_JSON, bytes))) => {
                    last_client_input = Instant::now();
                    if let Ok(msg) = serde_json::from_slice::<ClientMsg>(&bytes) {
                        match msg {
                            ClientMsg::Pointer { mask, x, y } => {
                                had_pointer_input = true;
                                coalesce_pointer(
                                    &mut pending_move,
                                    &mut input_state,
                                    mask,
                                    x,
                                    y,
                                    fb_w,
                                    fb_h,
                                );
                            }
                            other => {
                                if let Some((pm, px, py)) = pending_move.take() {
                                    input_state.handle_pointer(pm, px, py, fb_w, fb_h);
                                }
                                let emitted = handle_control_msg(
                                    other,
                                    &active_device_id,
                                    &nonce,
                                    peer,
                                    cfg,
                                    &mut tls,
                                    &mut input_state,
                                    &mut capturer,
                                    &mut active_quality,
                                    &mut active_fps,
                                    &mut frame_interval,
                                    &mut video,
                                    &mut last_clipboard,
                                    &mut files,
                                    &mut media_session,
                                );
                                if emitted {
                                    last_wire_activity = Instant::now();
                                }
                            }
                        }
                    }
                }
                Ok(Some(_)) => {}
                Ok(None) => break,
                Err(e) => return Err(e),
            }
        }
        if let Some((pm, px, py)) = pending_move.take() {
            input_state.handle_pointer(pm, px, py, fb_w, fb_h);
        }

        // 1b. Seamless clipboard sync (Laptop -> Android) every ~800ms when clipboard changes
        if last_clipboard_poll.elapsed() >= Duration::from_millis(800) {
            last_clipboard_poll = Instant::now();
            if let Some(cur) = clipboard::get_clipboard_text() {
                if !cur.is_empty() && cur != last_clipboard {
                    last_clipboard = cur.clone();
                    let _ = tls.write_json(&json!({"type":"clipboard_sync","text":cur}));
                    last_wire_activity = Instant::now();
                }
            }
        }

        // 2. Capture & stream dirty-region delta JPEG tiles (20ms burst immediately after pointer input)
        let effective_interval = if had_pointer_input {
            frame_interval.min(Duration::from_millis(20))
        } else {
            frame_interval
        };
        if last_frame.elapsed() >= effective_interval {
            if let Ok(frame) = capturer.capture() {
                if frame.width != fb_w || frame.height != fb_h {
                    fb_w = frame.width;
                    fb_h = frame.height;
                    tls.write_json(&json!({"type":"resize","width":fb_w,"height":fb_h}))?;
                    video.reset();
                }
                if video.encode_and_send(&mut tls, frame, active_quality)? {
                    last_wire_activity = Instant::now();
                }
            }
            last_frame = Instant::now();
        }

        // 2b. Stream WASAPI audio & webcam + enforce 5m anti-spyware auto-off
        if media_session.tick_and_stream(&mut tls, &cfg.audit_logs)? {
            last_wire_activity = Instant::now();
        }

        // 3. Guaranteed 2s keepalive heartbeat
        if last_wire_activity.elapsed() >= Duration::from_secs(2) {
            tls.write_frame(FRAME_JSON, br#"{"type":"hb"}"#)?;
            last_wire_activity = Instant::now();
        }
    }

    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn handle_control_msg(
    msg: ClientMsg,
    active_device_id: &str,
    nonce: &[u8; 32],
    peer: SocketAddr,
    cfg: &AndroidSessionConfig,
    tls: &mut ClientTransport,
    input_state: &mut InputState,
    capturer: &mut ScreenCapturer,
    active_quality: &mut u8,
    active_fps: &mut u32,
    frame_interval: &mut Duration,
    video: &mut VideoEncoder,
    last_clipboard: &mut String,
    files: &mut FileTransferSession,
    media_session: &mut MediaSession,
) -> bool {
    match msg {
        ClientMsg::Key { down, keysym } => {
            input_state.handle_key(down, keysym);
            false
        }
        ClientMsg::Text { value } => {
            for ch in value
                .chars()
                .filter(|c| !c.is_control() || *c == '\n' || *c == '\t')
                .take(512)
            {
                let ks = if (ch as u32) <= 0x7E {
                    ch as u32
                } else {
                    0x0100_0000 | (ch as u32)
                };
                input_state.handle_key(true, ks);
                input_state.handle_key(false, ks);
            }
            false
        }
        ClientMsg::Shortcut { name } => {
            send_named_shortcut(input_state, &name);
            false
        }
        ClientMsg::StreamConfig {
            scale,
            quality,
            fps,
        } => {
            capturer.set_scale(scale);
            *active_quality = quality.clamp(25, 90);
            *active_fps = fps.clamp(5, 30);
            *frame_interval = Duration::from_millis((1000 / *active_fps) as u64);
            video.reset();
            push_audit(
                &cfg.audit_logs,
                &format!(
                    "[Android] Stream config updated: scale={:.2}, quality={}, fps={}",
                    scale.clamp(0.35, 1.0),
                    *active_quality,
                    *active_fps
                ),
            );
            false
        }
        ClientMsg::ClipboardSet { text } => {
            if clipboard::set_clipboard_text(&text).is_ok() {
                *last_clipboard = text;
            }
            false
        }
        ClientMsg::ClipboardGet => {
            let cur = clipboard::get_clipboard_text().unwrap_or_default();
            *last_clipboard = cur.clone();
            let _ = tls.write_json(&json!({"type":"clipboard_sync","text":cur}));
            true
        }
        ClientMsg::FileList { path } => {
            files.send_file_list(tls, path.as_deref());
            true
        }
        ClientMsg::FileDownloadReq { path } => {
            let _ = files.stream_download(tls, &path, &cfg.audit_logs);
            true
        }
        ClientMsg::FileUploadStart {
            transfer_id,
            name,
            size,
        } => {
            files.start_upload(tls, transfer_id, &name, size);
            true
        }
        ClientMsg::FileUploadChunk {
            transfer_id,
            data_b64,
        } => {
            files.write_upload_chunk(&transfer_id, &data_b64);
            false
        }
        ClientMsg::FileUploadEnd { transfer_id } => {
            files.finish_upload(tls, &transfer_id, &cfg.audit_logs)
        }
        ClientMsg::AudioToggle { enabled } => {
            media_session.toggle_audio(enabled, tls, &cfg.audit_logs);
            true
        }
        ClientMsg::StepUpAuth {
            feature,
            totp_code,
            signature_b64,
        } => {
            let feat = feature.trim().to_ascii_lowercase();
            let res = verify_step_up(active_device_id, nonce, &feat, &totp_code, &signature_b64, cfg);
            media_session.apply_step_up(&feat, res, peer, tls, &cfg.audit_logs);
            true
        }
        ClientMsg::CameraStop => {
            media_session.stop_camera(tls, &cfg.audit_logs);
            true
        }
        ClientMsg::TalkbackStop => {
            media_session.stop_talkback(tls, &cfg.audit_logs);
            true
        }
        ClientMsg::Ping => {
            let _ = tls.write_frame(FRAME_JSON, br#"{"type":"pong"}"#);
            true
        }
        _ => false,
    }
}

fn coalesce_pointer(
    pending_move: &mut Option<(u8, u16, u16)>,
    input_state: &mut InputState,
    mask: u8,
    x: u16,
    y: u16,
    fb_w: u16,
    fb_h: u16,
) {
    if let Some((pm, px, py)) = *pending_move {
        if pm == mask {
            *pending_move = Some((mask, x, y));
        } else {
            input_state.handle_pointer(pm, px, py, fb_w, fb_h);
            input_state.handle_pointer(mask, x, y, fb_w, fb_h);
            *pending_move = None;
        }
    } else {
        *pending_move = Some((mask, x, y));
    }
}

fn send_named_shortcut(input: &mut InputState, name: &str) {
    let chord: &[u32] = match name {
        "esc" => &[0xFF1B],
        "enter" => &[0xFF0D],
        "backspace" => &[0xFF08],
        "alt_tab" => &[0xFFE9, 0xFF09],
        "win_d" => &[0xFFEB, b'd' as u32],
        "ctrl_shift_esc" => &[0xFFE3, 0xFFE1, 0xFF1B],
        "ctrl_c" => &[0xFFE3, b'c' as u32],
        "ctrl_v" => &[0xFFE3, b'v' as u32],
        _ => return,
    };
    for &ks in chord {
        input.handle_key(true, ks);
    }
    for &ks in chord.iter().rev() {
        input.handle_key(false, ks);
    }
}
