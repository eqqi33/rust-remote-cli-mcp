use std::collections::VecDeque;
use std::net::{IpAddr, TcpListener, UdpSocket};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::domain::registry::{
    PendingEnrollment, PersistedState, TrustedDevice, create_pending_enrollment, default_state_path,
};
use crate::domain::security::{RateLimiter, generate_otp, push_audit};
use crate::domain::totp::{TotpVerifier, render_qr_ascii};
use crate::infra::network::rendezvous::publish_encrypted_endpoint;
use crate::infra::network::tunnel::PublicTunnel;
use crate::protocol::android::{AndroidSessionConfig, handle_android_client};
use crate::protocol::rfb::{SessionConfig, handle_client};

#[derive(Debug, Clone)]
pub struct StartOptions {
    pub bind: String,
    pub port: u16,
    pub android_port: u16,
    pub fps: u32,
    pub scale: f32,
    pub jpeg_quality: u8,
    pub idle_min: u64,
    pub one_shot: bool,
    pub compat_vnc: bool,
    pub open_enrollment: bool,
    pub enable_tunnel: bool,
    pub tunnel_provider: String,
    pub max_auth_failures: Option<u32>,
    pub ban_minutes: Option<u64>,
}

impl Default for StartOptions {
    fn default() -> Self {
        Self {
            bind: "0.0.0.0".to_string(),
            port: 5900,
            android_port: 5901,
            fps: 15,
            scale: 0.75,
            jpeg_quality: 68,
            idle_min: 30,
            one_shot: false,
            compat_vnc: false,
            open_enrollment: false,
            enable_tunnel: false,
            tunnel_provider: "auto".to_string(),
            max_auth_failures: None,
            ban_minutes: None,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct SecurityConfigInfo {
    pub max_auth_failures: u32,
    pub ban_minutes: u64,
    pub allow_camera: bool,
    pub allow_talkback: bool,
    pub language: String,
    pub applied_to_active_session: bool,
    pub state_path: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct TotpSetupInfo {
    pub newly_created: bool,
    pub host: String,
    pub totp_secret_b32: String,
    pub otpauth_uri: String,
    pub state_path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub qr_png_path: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct EnrollmentQrInfo {
    pub host: String,
    pub lan_ip: String,
    pub android_port: u16,
    pub tls_sha256_fingerprint: String,
    pub enroll_token: String,
    pub expires_in_secs: u64,
    pub qr_json: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub qr_png_path: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SessionInfo {
    pub active: bool,
    pub version: &'static str,
    pub host: String,
    pub security: String,
    pub lan_ip: String,
    pub vnc_port: u16,
    pub android_port: u16,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tunnel_provider: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub public_host: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub public_port: Option<u16>,
    pub totp_2fa_enabled: bool,
    pub trusted_device_count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub otp: Option<String>,
    pub tls_sha256_fingerprint: String,
    pub idle_timeout_min: u64,
    pub max_auth_failures: u32,
    pub ban_minutes: u64,
    pub connected_clients: usize,
    pub android_playstore_app: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enrollment: Option<EnrollmentQrInfo>,
    pub recent_audit_logs: Vec<String>,
}

struct RunningHost {
    host: String,
    lan_ip: String,
    vnc_port: u16,
    android_port: u16,
    tunnel: Option<PublicTunnel>,
    security: String,
    fingerprint: String,
    idle_min: u64,
    otp: Arc<Mutex<String>>,
    persisted_state: Arc<Mutex<PersistedState>>,
    pending_enrollment: Arc<Mutex<Option<PendingEnrollment>>>,
    rate_limiter: RateLimiter,
    shutdown_flag: Arc<AtomicBool>,
    running_flag: Arc<AtomicBool>,
    connected_clients: Arc<AtomicUsize>,
    audit_logs: Arc<Mutex<VecDeque<String>>>,
    workers: Vec<JoinHandle<()>>,
}

pub struct RemoteHostManager {
    state_path: PathBuf,
    active: Option<RunningHost>,
}

impl Default for RemoteHostManager {
    fn default() -> Self {
        Self::new()
    }
}

impl RemoteHostManager {
    pub fn new() -> Self {
        Self {
            state_path: default_state_path(),
            active: None,
        }
    }

    #[cfg(test)]
    pub fn with_state_path(state_path: PathBuf) -> Self {
        Self {
            state_path,
            active: None,
        }
    }

    pub fn init_2fa(&mut self, reset: bool) -> Result<TotpSetupInfo, String> {
        let host = hostname();
        let mut st = PersistedState::load(&self.state_path);
        let (secret, uri, newly_created) = st.ensure_totp(&host, reset);
        let _ = st.ensure_tls_config(&host, false)?;
        st.save(&self.state_path)?;
        if let Some(h) = &self.active {
            *h.persisted_state.lock().unwrap() = st;
        }
        Ok(TotpSetupInfo {
            newly_created,
            host,
            totp_secret_b32: secret,
            otpauth_uri: uri,
            state_path: self.state_path.display().to_string(),
            qr_png_path: None,
        })
    }

    pub fn list_trusted_devices(&self) -> Vec<TrustedDevice> {
        if let Some(h) = &self.active {
            return h.persisted_state.lock().unwrap().trusted_devices.clone();
        }
        PersistedState::load(&self.state_path).trusted_devices
    }

    pub fn revoke_trusted_device(&mut self, device_id: &str) -> Result<bool, String> {
        let mut st = if let Some(h) = &self.active {
            h.persisted_state.lock().unwrap().clone()
        } else {
            PersistedState::load(&self.state_path)
        };
        let removed = st.revoke_device(device_id);
        if removed {
            st.save(&self.state_path)?;
            if let Some(h) = &self.active {
                *h.persisted_state.lock().unwrap() = st;
                push_audit(&h.audit_logs, &format!("Revoked trusted device {device_id}"));
            }
        }
        Ok(removed)
    }

    pub fn get_language(&self) -> String {
        if let Some(h) = &self.active {
            h.persisted_state.lock().unwrap().language.clone()
        } else {
            PersistedState::load(&self.state_path).language
        }
    }

    pub fn update_security_config(
        &mut self,
        max_auth_failures: Option<u32>,
        ban_minutes: Option<u64>,
        allow_camera: Option<bool>,
        allow_talkback: Option<bool>,
        language: Option<String>,
    ) -> Result<SecurityConfigInfo, String> {
        let mut st = if let Some(h) = &self.active {
            h.persisted_state.lock().unwrap().clone()
        } else {
            PersistedState::load(&self.state_path)
        };
        let (cur_max, cur_ban) = st.effective_rate_limit();
        let new_max = max_auth_failures.unwrap_or(cur_max).clamp(1, 50);
        let new_ban = ban_minutes.unwrap_or(cur_ban).clamp(1, 1440);
        let new_cam = allow_camera.unwrap_or(st.allow_camera);
        let new_tb = allow_talkback.unwrap_or(st.allow_talkback);
        let new_lang = match language.as_deref() {
            Some(raw) => crate::i18n::Lang::parse(raw)?.as_code().to_string(),
            None => st.language.clone(),
        };
        let changed = max_auth_failures.is_some()
            || ban_minutes.is_some()
            || allow_camera.is_some()
            || allow_talkback.is_some()
            || language.is_some();
        if changed {
            st.max_auth_failures = new_max;
            st.ban_minutes = new_ban;
            st.allow_camera = new_cam;
            st.allow_talkback = new_tb;
            st.language = new_lang.clone();
            st.save(&self.state_path)?;
        }
        let applied_live = if let Some(h) = &self.active {
            if changed {
                *h.persisted_state.lock().unwrap() = st;
                h.rate_limiter
                    .update_policy(new_max, Duration::from_secs(new_ban * 60));
                push_audit(
                    &h.audit_logs,
                    &format!(
                        "Updated security policy: {new_max} fails -> {new_ban}m ban | allow_camera={new_cam}, allow_talkback={new_tb}, lang={new_lang}"
                    ),
                );
            }
            true
        } else {
            false
        };
        Ok(SecurityConfigInfo {
            max_auth_failures: new_max,
            ban_minutes: new_ban,
            allow_camera: new_cam,
            allow_talkback: new_tb,
            language: new_lang,
            applied_to_active_session: applied_live,
            state_path: self.state_path.display().to_string(),
        })
    }

    pub fn create_enrollment(&mut self, ttl_secs: u64) -> Result<EnrollmentQrInfo, String> {
        if !self.is_running() {
            return Err("Start a remote session first before enrolling an Android device".into());
        }
        let h = self.active.as_ref().unwrap();
        let pending = create_pending_enrollment(ttl_secs);
        let token = pending.token.clone();
        *h.pending_enrollment.lock().unwrap() = Some(pending);

        let connect_host = h
            .tunnel
            .as_ref()
            .map(|t| t.public_host.clone())
            .unwrap_or_else(|| h.lan_ip.clone());
        let connect_port = h
            .tunnel
            .as_ref()
            .map(|t| t.public_port)
            .unwrap_or(h.android_port);

        let qr_json = serde_json::json!({
            "v": 1,
            "host": h.host,
            "ip": connect_host,
            "port": connect_port,
            "tls_fp": h.fingerprint,
            "enroll_token": token,
        })
        .to_string();

        push_audit(
            &h.audit_logs,
            &format!("Created single-use Android enrollment QR for {connect_host}:{connect_port} (TTL {ttl_secs}s)"),
        );

        Ok(EnrollmentQrInfo {
            host: h.host.clone(),
            lan_ip: connect_host,
            android_port: connect_port,
            tls_sha256_fingerprint: h.fingerprint.clone(),
            enroll_token: token,
            expires_in_secs: ttl_secs,
            qr_json,
            qr_png_path: None,
        })
    }

    pub fn is_running(&mut self) -> bool {
        if let Some(h) = &self.active {
            if h.running_flag.load(Ordering::Relaxed) {
                return true;
            }
        }
        self.cleanup_finished();
        false
    }

    fn cleanup_finished(&mut self) {
        if let Some(mut h) = self.active.take() {
            h.shutdown_flag.store(true, Ordering::Relaxed);
            for handle in h.workers.drain(..) {
                let _ = handle.join();
            }
        }
    }

    pub fn start(&mut self, opts: StartOptions, restart: bool) -> Result<SessionInfo, String> {
        if self.is_running() {
            if !restart {
                return Ok(self.status(true));
            }
            self.stop();
        }

        let host = hostname();
        let lan_ip = detect_lan_ip().unwrap_or_else(|| "127.0.0.1".to_string());
        let otp_value = generate_otp();

        let mut st = PersistedState::load(&self.state_path);
        // Ensure 2FA TOTP, persistent TLS cert, and E2E rendezvous credentials exist!
        let _ = st.ensure_totp(&host, false);
        let (tls_config, fingerprint) = st.ensure_tls_config(&host, false)?;
        let (rv_url, rv_topic, rv_key) = st.ensure_rendezvous();
        st.save(&self.state_path)?;

        let vnc_listener = TcpListener::bind((opts.bind.as_str(), opts.port))
            .map_err(|e| format!("bind VNC {}:{}: {e}", opts.bind, opts.port))?;
        vnc_listener
            .set_nonblocking(true)
            .map_err(|e| format!("VNC set_nonblocking: {e}"))?;
        let actual_vnc_port = vnc_listener
            .local_addr()
            .map(|a| a.port())
            .unwrap_or(opts.port);

        let android_listener = TcpListener::bind((opts.bind.as_str(), opts.android_port))
            .map_err(|e| format!("bind Android {}:{}: {e}", opts.bind, opts.android_port))?;
        android_listener
            .set_nonblocking(true)
            .map_err(|e| format!("Android set_nonblocking: {e}"))?;
        let actual_android_port = android_listener
            .local_addr()
            .map(|a| a.port())
            .unwrap_or(opts.android_port);

        let security = if opts.compat_vnc {
            "TLS 1.3 (VeNCrypt X509Vnc + Android Ed25519/2FA) + compat VNC".to_string()
        } else {
            "TLS 1.3 ONLY (VeNCrypt X509Vnc + Android Ed25519 + TOTP 2FA)".to_string()
        };

        let (persisted_max, persisted_ban) = st.effective_rate_limit();
        let effective_max_failures = opts.max_auth_failures.unwrap_or(persisted_max).clamp(1, 50);
        let effective_ban_minutes = opts.ban_minutes.unwrap_or(persisted_ban).clamp(1, 1440);

        let otp = Arc::new(Mutex::new(otp_value));
        let persisted_state = Arc::new(Mutex::new(st));
        let pending_enrollment = Arc::new(Mutex::new(None));
        let totp_verifier = TotpVerifier::new();
        let rate_limiter = RateLimiter::new(
            effective_max_failures,
            Duration::from_secs(effective_ban_minutes * 60),
        );
        let shutdown_flag = Arc::new(AtomicBool::new(false));
        let running_flag = Arc::new(AtomicBool::new(true));
        let connected_clients = Arc::new(AtomicUsize::new(0));
        let audit_logs = Arc::new(Mutex::new(VecDeque::with_capacity(60)));

        let vnc_cfg = SessionConfig {
            otp: Arc::clone(&otp),
            persisted_state: Arc::clone(&persisted_state),
            totp_verifier: totp_verifier.clone(),
            server_name: format!("{host} (rust-remote-desktop-cli)"),
            tls_config: Arc::clone(&tls_config),
            allow_compat_vnc: opts.compat_vnc,
            fps: opts.fps.clamp(4, 30),
            scale: opts.scale.clamp(0.4, 1.0),
            rate_limiter: rate_limiter.clone(),
            shutdown_flag: Arc::clone(&shutdown_flag),
            audit_logs: Arc::clone(&audit_logs),
        };

        let android_cfg = AndroidSessionConfig {
            hostname: host.clone(),
            tls_sha256_fp: fingerprint.clone(),
            otp: Arc::clone(&otp),
            state_path: self.state_path.clone(),
            persisted_state: Arc::clone(&persisted_state),
            pending_enrollment: Arc::clone(&pending_enrollment),
            totp_verifier,
            tls_config,
            fps: opts.fps.clamp(4, 30),
            scale: opts.scale.clamp(0.4, 1.0),
            jpeg_quality: opts.jpeg_quality.clamp(35, 90),
            rate_limiter: rate_limiter.clone(),
            shutdown_flag: Arc::clone(&shutdown_flag),
            audit_logs: Arc::clone(&audit_logs),
        };

        push_audit(
            &audit_logs,
            &format!(
                "Listening: VNC/AVNC {lan_ip}:{actual_vnc_port} | Native Android 2FA {lan_ip}:{actual_android_port}"
            ),
        );

        let idle_limit = Duration::from_secs(opts.idle_min.max(1) * 60);
        let one_shot = opts.one_shot;
        let last_activity = Arc::new(Mutex::new(Instant::now()));

        // Worker 1: RFB / VeNCrypt (Play Store AVNC)
        let w1_shutdown = Arc::clone(&shutdown_flag);
        let w1_running = Arc::clone(&running_flag);
        let w1_conn = Arc::clone(&connected_clients);
        let w1_logs = Arc::clone(&audit_logs);
        let w1_activity = Arc::clone(&last_activity);
        let w1 = thread::spawn(move || {
            while !w1_shutdown.load(Ordering::Relaxed) {
                match vnc_listener.accept() {
                    Ok((stream, peer)) => {
                        if w1_conn.compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire).is_err() {
                            push_audit(&w1_logs, &format!("[VNC] REJECTED {peer}: another session is already active"));
                            drop(stream);
                            continue;
                        }
                        push_audit(&w1_logs, &format!("[VNC] Incoming from {peer}"));
                        match handle_client(stream, peer, &vnc_cfg) {
                            Ok(()) => {
                                push_audit(&w1_logs, &format!("[VNC] Closed for {peer}"));
                                *w1_activity.lock().unwrap() = Instant::now();
                            }
                            Err(e) => push_audit(&w1_logs, &format!("[VNC] Ended for {peer}: {e}")),
                        }
                        w1_conn.store(0, Ordering::Release);
                        if one_shot {
                            w1_shutdown.store(true, Ordering::Relaxed);
                            break;
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        if w1_conn.load(Ordering::Acquire) == 0
                            && w1_activity.lock().unwrap().elapsed() >= idle_limit
                        {
                            push_audit(&w1_logs, "Idle timeout reached; shutting down safely.");
                            w1_shutdown.store(true, Ordering::Relaxed);
                            break;
                        }
                        thread::sleep(Duration::from_millis(80));
                    }
                    Err(e) => {
                        push_audit(&w1_logs, &format!("[VNC] Accept error: {e}"));
                        thread::sleep(Duration::from_millis(200));
                    }
                }
            }
            w1_running.store(false, Ordering::Relaxed);
        });

        // Worker 2: Native Android TLS 1.3 + Ed25519 + TOTP 2FA + JPEG stream
        let w2_shutdown = Arc::clone(&shutdown_flag);
        let w2_conn = Arc::clone(&connected_clients);
        let w2_logs = Arc::clone(&audit_logs);
        let w2_activity = Arc::clone(&last_activity);
        let w2 = thread::spawn(move || {
            while !w2_shutdown.load(Ordering::Relaxed) {
                match android_listener.accept() {
                    Ok((stream, peer)) => {
                        if w2_conn.compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire).is_err() {
                            push_audit(&w2_logs, &format!("[Android] REJECTED {peer}: another session is already active"));
                            drop(stream);
                            continue;
                        }
                        push_audit(&w2_logs, &format!("[Android] Incoming TLS from {peer}"));
                        match handle_android_client(stream, peer, &android_cfg) {
                            Ok(()) => {
                                push_audit(&w2_logs, &format!("[Android] Closed for {peer}"));
                                *w2_activity.lock().unwrap() = Instant::now();
                            }
                            Err(e) => {
                                push_audit(&w2_logs, &format!("[Android] Ended for {peer}: {e}"))
                            }
                        }
                        w2_conn.store(0, Ordering::Release);
                        if one_shot {
                            w2_shutdown.store(true, Ordering::Relaxed);
                            break;
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(80));
                    }
                    Err(e) => {
                        push_audit(&w2_logs, &format!("[Android] Accept error: {e}"));
                        thread::sleep(Duration::from_millis(200));
                    }
                }
            }
        });

        let tunnel = if opts.enable_tunnel {
            let log_ref = Arc::clone(&audit_logs);
            let t = PublicTunnel::start(actual_android_port, &opts.tunnel_provider, |msg| {
                push_audit(&log_ref, msg);
            })?;
            push_audit(
                &audit_logs,
                &format!(
                    "Public 5G/Internet Tunnel ACTIVE [{}]: {}:{} -> 127.0.0.1:{}",
                    t.provider, t.public_host, t.public_port, actual_android_port
                ),
            );
            // Best-effort E2E AES-256-GCM publish to rendezvous so enrolled Android auto-discovers new host:port
            match publish_encrypted_endpoint(
                &rv_url,
                &rv_topic,
                &rv_key,
                &host,
                &t.public_host,
                t.public_port,
            ) {
                Ok(()) => push_audit(
                    &audit_logs,
                    &format!("Auto-Discovery E2E published to {rv_url} (encrypted AES-256-GCM)"),
                ),
                Err(e) => push_audit(
                    &audit_logs,
                    &format!("Auto-Discovery publish skipped (fallback: manual Edit Host:Port): {e}"),
                ),
            }
            Some(t)
        } else {
            None
        };

        self.active = Some(RunningHost {
            host,
            lan_ip,
            vnc_port: actual_vnc_port,
            android_port: actual_android_port,
            tunnel,
            security,
            fingerprint,
            idle_min: opts.idle_min,
            otp,
            persisted_state,
            pending_enrollment,
            rate_limiter,
            shutdown_flag,
            running_flag,
            connected_clients,
            audit_logs,
            workers: vec![w1, w2],
        });

        let mut info = self.status(true);
        if opts.open_enrollment {
            info.enrollment = self.create_enrollment(300).ok();
        }
        Ok(info)
    }

    pub fn stop(&mut self) -> bool {
        if self.active.is_some() {
            self.cleanup_finished();
            true
        } else {
            false
        }
    }

    pub fn rotate_otp(&mut self) -> Result<SessionInfo, String> {
        if !self.is_running() {
            return Err("No active remote desktop session".to_string());
        }
        if let Some(h) = &self.active {
            let new_otp = generate_otp();
            *h.otp.lock().unwrap() = new_otp;
            push_audit(&h.audit_logs, "OTP rotated via CLI/MCP");
        }
        Ok(self.status(true))
    }

    pub fn wait_until_stopped(&mut self) {
        if let Some(h) = &mut self.active {
            for handle in h.workers.drain(..) {
                let _ = handle.join();
            }
        }
        self.active = None;
    }

    pub fn status(&mut self, include_otp: bool) -> SessionInfo {
        let running = self.is_running();
        if let Some(h) = &self.active {
            let st = h.persisted_state.lock().unwrap();
            let logs = h.audit_logs.lock().unwrap().iter().cloned().collect();
            SessionInfo {
                active: running,
                version: env!("CARGO_PKG_VERSION"),
                host: h.host.clone(),
                security: h.security.clone(),
                lan_ip: h.lan_ip.clone(),
                vnc_port: h.vnc_port,
                android_port: h.android_port,
                tunnel_provider: h.tunnel.as_ref().map(|t| t.provider.clone()),
                public_host: h.tunnel.as_ref().map(|t| t.public_host.clone()),
                public_port: h.tunnel.as_ref().map(|t| t.public_port),
                totp_2fa_enabled: st.totp_secret_b32.is_some(),
                trusted_device_count: st.trusted_devices.len(),
                otp: if include_otp {
                    Some(h.otp.lock().unwrap().clone())
                } else {
                    None
                },
                tls_sha256_fingerprint: h.fingerprint.clone(),
                idle_timeout_min: h.idle_min,
                max_auth_failures: h.rate_limiter.policy().0,
                ban_minutes: h.rate_limiter.policy().1.as_secs() / 60,
                connected_clients: h.connected_clients.load(Ordering::Relaxed),
                android_playstore_app: "AVNC (Gaurav Ujjwal) or RustRemote Android",
                enrollment: None,
                recent_audit_logs: logs,
            }
        } else {
            let st = PersistedState::load(&self.state_path);
            let (max_auth_failures, ban_minutes) = st.effective_rate_limit();
            SessionInfo {
                active: false,
                version: env!("CARGO_PKG_VERSION"),
                host: hostname(),
                security: "TLS 1.3 ONLY (VeNCrypt X509Vnc + Android Ed25519 + TOTP 2FA)".to_string(),
                lan_ip: detect_lan_ip().unwrap_or_else(|| "127.0.0.1".to_string()),
                vnc_port: 5900,
                android_port: 5901,
                tunnel_provider: None,
                public_host: None,
                public_port: None,
                totp_2fa_enabled: st.totp_secret_b32.is_some(),
                trusted_device_count: st.trusted_devices.len(),
                otp: None,
                tls_sha256_fingerprint: st.tls_sha256_fp.unwrap_or_default(),
                idle_timeout_min: 30,
                max_auth_failures,
                ban_minutes,
                connected_clients: 0,
                android_playstore_app: "AVNC (Gaurav Ujjwal) or RustRemote Android",
                enrollment: None,
                recent_audit_logs: Vec::new(),
            }
        }
    }
}

impl Drop for RemoteHostManager {
    fn drop(&mut self) {
        self.stop();
    }
}

pub fn print_qr_block(label: &str, data: &str) {
    println!("--- {label} ---");
    print!("{}", render_qr_ascii(data));
}

fn hostname() -> String {
    if let Ok(name) = std::env::var("COMPUTERNAME") {
        if !name.trim().is_empty() {
            return name;
        }
    }
    if let Ok(name) = std::env::var("HOSTNAME") {
        if !name.trim().is_empty() {
            return name;
        }
    }
    if let Ok(name) = std::fs::read_to_string("/etc/hostname") {
        let trimmed = name.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    "Remote-PC".to_string()
}

pub fn detect_lan_ip() -> Option<String> {
    let sock = UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.connect("8.8.8.8:80").ok()?;
    match sock.local_addr().ok()?.ip() {
        IpAddr::V4(v4) if !v4.is_loopback() => Some(v4.to_string()),
        _ => None,
    }
}
