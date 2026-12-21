use std::collections::VecDeque;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use serde_json::json;

use crate::domain::registry::PersistedState;
use crate::domain::security::{ct_eq_bytes, generate_otp, push_audit};
use crate::domain::totp::TotpCheck;
use crate::infra::platform::service;
use crate::protocol::android::session::{AndroidSessionConfig, ClientMsg};
use crate::protocol::android::transport::{ClientTransport, FRAME_JSON};

pub enum HandshakeOutcome {
    Enrolled,
    Authenticated(String),
}

/// Builds a domain-separated byte vector `<prefix><nonce>|<tls_fp>|<part1>|<part2>...`
/// used for Ed25519 signature verification across Enroll, Auth V2, and Step-Up 2FA.
pub fn build_bound_payload(prefix: &[u8], nonce: &[u8; 32], tls_fp: &str, parts: &[&str]) -> Vec<u8> {
    let mut buf = Vec::with_capacity(200);
    buf.extend_from_slice(prefix);
    buf.extend_from_slice(nonce);
    buf.push(b'|');
    buf.extend_from_slice(tls_fp.as_bytes());
    for part in parts {
        buf.push(b'|');
        buf.extend_from_slice(part.as_bytes());
    }
    buf
}

pub fn authenticate_or_enroll(
    tls: &mut ClientTransport,
    peer: SocketAddr,
    nonce: &[u8; 32],
    cfg: &AndroidSessionConfig,
) -> Result<HandshakeOutcome, String> {
    let (kind, payload) = tls.read_frame()?;
    if kind != FRAME_JSON {
        return Err("Expected JSON auth/enroll frame".to_string());
    }
    let first_msg: ClientMsg =
        serde_json::from_slice(&payload).map_err(|e| format!("parse first msg: {e}"))?;

    match first_msg {
        ClientMsg::Enroll {
            enroll_token,
            device_id,
            device_name,
            ed25519_pubkey_b64,
            signature_b64,
            totp_code,
        } => {
            handle_enroll(
                tls,
                peer,
                nonce,
                cfg,
                enroll_token,
                device_id,
                device_name,
                ed25519_pubkey_b64,
                signature_b64,
                totp_code,
            )?;
            Ok(HandshakeOutcome::Enrolled)
        }
        ClientMsg::Auth {
            device_id,
            signature_b64,
            totp_code,
            session_code,
        } => {
            let id = handle_auth(tls, peer, nonce, cfg, device_id, signature_b64, totp_code, session_code)?;
            Ok(HandshakeOutcome::Authenticated(id))
        }
        _ => Err("Expected enroll or auth message first".to_string()),
    }
}

#[allow(clippy::too_many_arguments)]
fn handle_enroll(
    tls: &mut ClientTransport,
    peer: SocketAddr,
    nonce: &[u8; 32],
    cfg: &AndroidSessionConfig,
    enroll_token: String,
    device_id: String,
    device_name: String,
    ed25519_pubkey_b64: String,
    signature_b64: String,
    totp_code: String,
) -> Result<(), String> {
    // 1. Constant-time check of enrollment token (auto-revoke after 5 failed attempts across any IP)
    let token_valid = {
        let mut guard = cfg.pending_enrollment.lock().unwrap();
        match guard.as_mut() {
            Some(p) if Instant::now() <= p.expires_at => {
                if ct_eq_bytes(p.token.as_bytes(), enroll_token.trim().as_bytes()) {
                    true
                } else {
                    p.failed_attempts = p.failed_attempts.saturating_add(1);
                    if p.failed_attempts >= 5 {
                        *guard = None;
                        push_audit(
                            &cfg.audit_logs,
                            "[Android] Enrollment auto-revoked after 5 failed attempts",
                        );
                    }
                    false
                }
            }
            _ => false,
        }
    };
    if !token_valid {
        let _ = tls.write_json(&json!({"type":"error","message":"Enrollment token invalid or expired"}));
        cfg.rate_limiter.record_failure(peer.ip(), Instant::now());
        return Err("Invalid/expired enrollment token".to_string());
    }

    // 2. Cryptographic Proof-of-Possession of the Ed25519 private key bound to nonce + TLS FP + token + TOTP
    let pop_msg = build_bound_payload(
        b"RUST-REMOTE-ENROLL-V1|",
        nonce,
        &cfg.tls_sha256_fp,
        &[enroll_token.trim(), totp_code.trim()],
    );
    if let Err(e) =
        PersistedState::verify_raw_ed25519_pop(&ed25519_pubkey_b64, &pop_msg, &signature_b64)
    {
        let _ = tls.write_json(&json!({"type":"error","message":"Device key Proof-of-Possession failed"}));
        cfg.rate_limiter.record_failure(peer.ip(), Instant::now());
        return Err(e);
    }

    // 3. Verify 6-digit RFC 6238 TOTP 2FA with monotonic DPAPI anti-replay floor
    let totp_check = {
        let st = cfg.persisted_state.lock().unwrap();
        match st.totp_secret_b32.as_deref() {
            Some(secret) => cfg
                .totp_verifier
                .verify_now_with_floor(secret, &totp_code, st.last_used_totp_step),
            None => TotpCheck::Invalid,
        }
    };
    let totp_step = match totp_check {
        TotpCheck::Valid(step) => step,
        TotpCheck::Reused => {
            let _ = tls.write_json(&json!({"type":"error","message":"Kode 2FA ini sudah terpakai. Tunggu kode 6-digit berikutnya (30 detik) lalu coba lagi."}));
            push_audit(
                &cfg.audit_logs,
                &format!("[Android] Enroll TOTP reused (waiting next 30s code, no rate-limit) from {peer}"),
            );
            return Err("2FA code already used; wait for next code".to_string());
        }
        TotpCheck::Invalid => {
            let mut guard = cfg.pending_enrollment.lock().unwrap();
            if let Some(p) = guard.as_mut() {
                p.failed_attempts = p.failed_attempts.saturating_add(1);
                if p.failed_attempts >= 5 {
                    *guard = None;
                    push_audit(
                        &cfg.audit_logs,
                        "[Android] Enrollment auto-revoked after 5 failed 2FA attempts",
                    );
                }
            }
            let _ = tls.write_json(&json!({"type":"error","message":"Kode 2FA 6-digit salah"}));
            cfg.rate_limiter.record_failure(peer.ip(), Instant::now());
            return Err("Invalid 2FA TOTP during enrollment".to_string());
        }
    };

    // 4. All checks passed -> consume single-use enrollment token atomically & register device
    let consumed = {
        let mut guard = cfg.pending_enrollment.lock().unwrap();
        match guard.as_ref() {
            Some(p)
                if Instant::now() <= p.expires_at
                    && ct_eq_bytes(p.token.as_bytes(), enroll_token.trim().as_bytes()) =>
            {
                *guard = None;
                true
            }
            _ => false,
        }
    };
    if !consumed {
        return Err("Enrollment token already consumed".to_string());
    }

    let (dev, rv_url, rv_topic, rv_key) = {
        let mut st = cfg.persisted_state.lock().unwrap();
        st.last_used_totp_step = st.last_used_totp_step.max(totp_step);
        let (rv_url, rv_topic, rv_key) = st.ensure_rendezvous();
        let dev = st.register_device(device_id, device_name, ed25519_pubkey_b64)?;
        st.save(&cfg.state_path)?;
        (dev, rv_url, rv_topic, rv_key)
    };

    cfg.rate_limiter.record_success(peer.ip());
    push_audit(
        &cfg.audit_logs,
        &format!(
            "[Android] ENROLLED trusted device '{}' ({}) from {peer}",
            dev.name, dev.device_id
        ),
    );
    tls.write_json(&json!({
        "type": "enrolled",
        "ok": true,
        "host": cfg.hostname,
        "device_id": dev.device_id,
        "device_name": dev.name,
        "rendezvous_url": rv_url,
        "rendezvous_topic": rv_topic,
        "rendezvous_key_b64": rv_key,
    }))
}

#[allow(clippy::too_many_arguments)]
fn handle_auth(
    tls: &mut ClientTransport,
    peer: SocketAddr,
    nonce: &[u8; 32],
    cfg: &AndroidSessionConfig,
    device_id: String,
    signature_b64: String,
    totp_code: String,
    session_code: String,
) -> Result<String, String> {
    let clean_totp = totp_code.trim();
    let clean_session_code = session_code.trim().to_ascii_uppercase();

    // Require Dual Verification: 6-digit 2FA TOTP + 8-char Host Session Code bound in Ed25519 signature
    let bound_msg = build_bound_payload(
        b"RUST-REMOTE-AUTH-V2|",
        nonce,
        &cfg.tls_sha256_fp,
        &[clean_totp, &clean_session_code],
    );

    enum AuthOutcome {
        Ok(String),
        TotpReused,
        BadSessionCode,
        Failed(&'static str),
    }

    let expected_otp = cfg.otp.lock().unwrap().clone();
    let auth_result = {
        let mut st = cfg.persisted_state.lock().unwrap();
        match st.verify_device_signature(&device_id, &bound_msg, &signature_b64) {
            Ok(name) => {
                if clean_session_code.is_empty()
                    || !ct_eq_bytes(
                        clean_session_code.as_bytes(),
                        expected_otp.trim().to_ascii_uppercase().as_bytes(),
                    )
                {
                    AuthOutcome::BadSessionCode
                } else {
                    let floor = st.last_used_totp_step;
                    let check = match st.totp_secret_b32.as_deref() {
                        Some(secret) => cfg
                            .totp_verifier
                            .verify_now_with_floor(secret, clean_totp, floor),
                        None => TotpCheck::Invalid,
                    };
                    match check {
                        TotpCheck::Valid(step) => {
                            st.last_used_totp_step = st.last_used_totp_step.max(step);
                            let _ = st.save(&cfg.state_path);
                            AuthOutcome::Ok(name)
                        }
                        TotpCheck::Reused => AuthOutcome::TotpReused,
                        TotpCheck::Invalid => AuthOutcome::Failed("2FA failed"),
                    }
                }
            }
            Err(_) => AuthOutcome::Failed("device/signature failed"),
        }
    };

    let dev_name = match auth_result {
        AuthOutcome::Ok(name) => name,
        AuthOutcome::TotpReused => {
            let _ = tls.write_json(&json!({"type":"error","message":"Kode 2FA ini sudah terpakai. Tunggu kode 6-digit berikutnya (30 detik) lalu coba lagi."}));
            push_audit(
                &cfg.audit_logs,
                &format!("[Android] AUTH WAIT (2FA code already used, waiting next 30s code; no rate-limit) from {peer}"),
            );
            return Err("2FA code already used; wait for next code".to_string());
        }
        AuthOutcome::BadSessionCode => {
            let _ = tls.write_json(&json!({"type":"error","message":"Kode Verifikasi Sesi Laptop salah. Cek kode 8-karakter aktif di laptop."}));
            let banned = cfg.rate_limiter.record_failure(peer.ip(), Instant::now());
            push_audit(
                &cfg.audit_logs,
                &format!(
                    "[Android] AUTH FAILED (session_code mismatch){} from {peer}",
                    if banned { " + BANNED" } else { "" }
                ),
            );
            return Err("Session verification code mismatch".to_string());
        }
        AuthOutcome::Failed(reason) => {
            let _ = tls.write_json(&json!({"type":"error","message":"Autentikasi gagal (kunci perangkat atau kode 2FA salah)"}));
            let banned = cfg.rate_limiter.record_failure(peer.ip(), Instant::now());
            push_audit(
                &cfg.audit_logs,
                &format!(
                    "[Android] AUTH FAILED ({reason}){} from {peer}",
                    if banned { " + BANNED" } else { "" }
                ),
            );
            return Err("Authentication failed".to_string());
        }
    };

    cfg.rate_limiter.record_success(peer.ip());
    // Immediately rotate the single-use 8-char Session Code once claimed
    let next_otp = generate_otp();
    *cfg.otp.lock().unwrap() = next_otp.clone();
    service::write_session_snapshot(&next_otp, None, None);
    push_audit(
        &cfg.audit_logs,
        &format!(
            "[Android] AUTH SUCCESS (Ed25519 + 2FA + SessionCode) for '{dev_name}' ({peer}) | Session code claimed -> rotated: {next_otp}"
        ),
    );
    Ok(device_id)
}

/// Verifies Step-Up 2FA for sensitive media features (`camera`, `talkback`, or combined `media`).
/// Returns `(allow_start_camera, allow_start_talkback)` on success.
pub fn verify_step_up(
    active_device_id: &str,
    nonce: &[u8; 32],
    feature: &str,
    totp_code: &str,
    signature_b64: &str,
    cfg: &AndroidSessionConfig,
) -> Result<(bool, bool), String> {
    let feat = feature.trim().to_ascii_lowercase();
    let clean_totp = totp_code.trim();
    let bound = build_bound_payload(
        b"RUST-REMOTE-STEPUP-V1|",
        nonce,
        &cfg.tls_sha256_fp,
        &[&feat, clean_totp],
    );

    let mut st = cfg.persisted_state.lock().unwrap();
    let (want_cam, want_tb, host_allowed) = match feat.as_str() {
        "camera" => (true, false, st.allow_camera),
        "talkback" => (false, true, st.allow_talkback),
        "media" => (
            st.allow_camera,
            st.allow_talkback,
            st.allow_camera || st.allow_talkback,
        ),
        _ => (false, false, false),
    };
    if !host_allowed {
        if feat == "media" {
            return Err("Kamera & Mic Talkback dikunci (OFF) di laptop. Aktifkan dulu di laptop via `config --allow-camera true --allow-talkback true` atau MCP.".to_string());
        }
        return Err(format!(
            "Fitur '{feat}' dikunci (OFF) di laptop. Aktifkan dulu di laptop via `config --allow-{feat} true` atau MCP."
        ));
    }
    if st
        .verify_device_signature(active_device_id, &bound, signature_b64)
        .is_err()
    {
        return Err("Tanda tangan Ed25519 perangkat tidak valid".to_string());
    }
    let floor = st.last_used_totp_step;
    match st.totp_secret_b32.as_deref() {
        Some(secret) => match cfg
            .totp_verifier
            .verify_now_with_floor(secret, clean_totp, floor)
        {
            TotpCheck::Valid(step) => {
                st.last_used_totp_step = st.last_used_totp_step.max(step);
                let _ = st.save(&cfg.state_path);
                Ok((want_cam, want_tb))
            }
            TotpCheck::Reused => Err(
                "Kode 2FA sudah terpakai. Tunggu kode 6-digit berikutnya (30 detik)."
                    .to_string(),
            ),
            TotpCheck::Invalid => Err("Kode 2FA Step-Up salah".to_string()),
        },
        None => Err("2FA belum diinisialisasi di laptop".to_string()),
    }
}

/// RAII guard that rotates the single-use 8-char Session Code when an Android session disconnects.
pub struct DisconnectOtpGuard<'a> {
    pub otp: &'a Arc<Mutex<String>>,
    pub audit_logs: &'a Arc<Mutex<VecDeque<String>>>,
}

impl Drop for DisconnectOtpGuard<'_> {
    fn drop(&mut self) {
        let next_otp = generate_otp();
        *self.otp.lock().unwrap() = next_otp.clone();
        service::write_session_snapshot(&next_otp, None, None);
        push_audit(
            self.audit_logs,
            &format!("[Android] Session disconnected -> session code auto-rotated: {next_otp}"),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use base64::Engine;
    use base64::engine::general_purpose::STANDARD as B64;
    use ed25519_dalek::{Signer, SigningKey};

    use crate::domain::security::{RateLimiter, build_ephemeral_tls_config};
    use crate::domain::totp::{TotpVerifier, compute_totp, generate_totp_secret_base32};

    fn make_test_cfg(
        allow_camera: bool,
        allow_talkback: bool,
    ) -> (AndroidSessionConfig, SigningKey, String, String) {
        let mut sk_bytes = [0u8; 32];
        for (i, b) in sk_bytes.iter_mut().enumerate() {
            *b = (i as u8).wrapping_mul(7).wrapping_add(13);
        }
        let signing_key = SigningKey::from_bytes(&sk_bytes);
        let pub_b64 = B64.encode(signing_key.verifying_key().to_bytes());
        let secret = generate_totp_secret_base32();

        let mut st = PersistedState::default();
        st.totp_secret_b32 = Some(secret.clone());
        st.allow_camera = allow_camera;
        st.allow_talkback = allow_talkback;
        st.register_device("dev-1".to_string(), "Xiaomi".to_string(), pub_b64)
            .unwrap();

        let (tls_config, tls_fp) = build_ephemeral_tls_config("test-host").unwrap();
        let state_path = std::env::temp_dir().join(format!(
            "rr-auth-test-{}.dpapi",
            std::process::id()
        ));
        let cfg = AndroidSessionConfig {
            hostname: "TEST-PC".to_string(),
            tls_sha256_fp: tls_fp.clone(),
            otp: Arc::new(Mutex::new("INITCODE".to_string())),
            state_path,
            persisted_state: Arc::new(Mutex::new(st)),
            pending_enrollment: Arc::new(Mutex::new(None)),
            totp_verifier: TotpVerifier::new(),
            tls_config,
            fps: 15,
            scale: 0.6,
            jpeg_quality: 50,
            rate_limiter: RateLimiter::new(5, Duration::from_secs(600)),
            shutdown_flag: Arc::new(AtomicBool::new(false)),
            audit_logs: Arc::new(Mutex::new(VecDeque::new())),
        };
        (cfg, signing_key, secret, tls_fp)
    }

    #[test]
    fn build_bound_payload_formats_domain_separated_fields() {
        let nonce = [0xABu8; 32];
        let payload = build_bound_payload(b"RUST-REMOTE-STEPUP-V1|", &nonce, "AA:BB", &["media", "123456"]);
        assert!(payload.starts_with(b"RUST-REMOTE-STEPUP-V1|"));
        assert_eq!(&payload[22..54], &nonce);
        assert!(payload.ends_with(b"|AA:BB|media|123456"));
    }

    #[test]
    fn verify_step_up_blocks_when_host_locked_off() {
        let (cfg, sk, secret, tls_fp) = make_test_cfg(false, false);
        let nonce = [1u8; 32];
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
        let code = compute_totp(&secret, now).unwrap();
        let bound = build_bound_payload(b"RUST-REMOTE-STEPUP-V1|", &nonce, &tls_fp, &["media", &code]);
        let sig = B64.encode(sk.sign(&bound).to_bytes());

        let err = verify_step_up("dev-1", &nonce, "media", &code, &sig, &cfg).unwrap_err();
        assert!(err.contains("dikunci (OFF)"));
    }

    #[test]
    fn verify_step_up_unlocks_combined_media_and_blocks_replay() {
        let (cfg, sk, secret, tls_fp) = make_test_cfg(true, true);
        let nonce = [2u8; 32];
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
        let code = compute_totp(&secret, now).unwrap();
        let bound = build_bound_payload(b"RUST-REMOTE-STEPUP-V1|", &nonce, &tls_fp, &["media", &code]);
        let sig = B64.encode(sk.sign(&bound).to_bytes());

        let (cam, tb) = verify_step_up("dev-1", &nonce, "media", &code, &sig, &cfg).unwrap();
        assert!(cam && tb);

        // Immediate reuse of same 30s TOTP step must be blocked by monotonic anti-replay
        let replay_err = verify_step_up("dev-1", &nonce, "media", &code, &sig, &cfg).unwrap_err();
        assert!(replay_err.contains("sudah terpakai"));

        // Invalid signature must be rejected
        let bad_sig = B64.encode([0u8; 64]);
        let sig_err = verify_step_up("dev-1", &nonce, "camera", &code, &bad_sig, &cfg).unwrap_err();
        assert!(sig_err.contains("Ed25519"));
        let _ = std::fs::remove_file(&cfg.state_path);
    }

    #[test]
    fn disconnect_otp_guard_rotates_code_on_drop() {
        let otp = Arc::new(Mutex::new("OLD12345".to_string()));
        let logs = Arc::new(Mutex::new(VecDeque::new()));
        {
            let _guard = DisconnectOtpGuard {
                otp: &otp,
                audit_logs: &logs,
            };
        }
        let rotated = otp.lock().unwrap().clone();
        assert_eq!(rotated.len(), 8);
        assert_ne!(rotated, "OLD12345");
        assert!(!logs.lock().unwrap().is_empty());
    }
}
