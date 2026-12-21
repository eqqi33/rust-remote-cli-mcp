use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rand::Rng;
#[cfg(test)]
use rcgen::{CertificateParams, DnType, KeyPair};
#[cfg(test)]
use rustls::ServerConfig;
#[cfg(test)]
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
#[cfg(test)]
use sha2::{Digest, Sha256};

/// Constant-time byte-slice equality (prevents timing side-channels on tokens/secrets).
pub fn ct_eq_bytes(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for i in 0..a.len() {
        diff |= a[i] ^ b[i];
    }
    diff == 0
}

const OTP_ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

/// Generates a cryptographically random 8-character OTP (RFC 6143 VNC max 8 chars, no ambiguous O/0/I/1).
pub fn generate_otp() -> String {
    let mut rng = rand::thread_rng();
    (0..8)
        .map(|_| {
            let idx = rng.gen_range(0..OTP_ALPHABET.len());
            OTP_ALPHABET[idx] as char
        })
        .collect()
}

/// Generates a fresh ephemeral ECDSA P-256 self-signed X.509 certificate in RAM + rustls ServerConfig
/// and returns `(Arc<ServerConfig>, sha256_fingerprint_colon_hex)`.
#[cfg(test)]
#[allow(deprecated)]
pub fn build_ephemeral_tls_config(hostname: &str) -> Result<(Arc<ServerConfig>, String), String> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());

    let key_pair = KeyPair::generate().map_err(|e| format!("generate ECDSA key: {e}"))?;
    let mut params = CertificateParams::new(vec![
        hostname.to_string(),
        "localhost".to_string(),
        "127.0.0.1".to_string(),
    ])
    .map_err(|e| format!("cert params: {e}"))?;
    params.distinguished_name.push(
        DnType::CommonName,
        format!("rust-remote-desktop-cli ({hostname})"),
    );

    let cert = params
        .self_signed(&key_pair)
        .map_err(|e| format!("self-sign cert: {e}"))?;

    let der_bytes = cert.der().to_vec();
    let digest = Sha256::digest(&der_bytes);
    let fingerprint = digest
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(":");

    let cert_der = CertificateDer::from(der_bytes);
    let key_der = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key_pair.serialize_der()));

    let server_config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| format!("rustls protocol versions: {e}"))?
        .with_no_client_auth()
        .with_single_cert(vec![cert_der], key_der)
        .map_err(|e| format!("rustls ServerConfig: {e}"))?;

    Ok((Arc::new(server_config), fingerprint))
}

#[derive(Debug)]
struct RateLimiterInner {
    max_failures: u32,
    ban_duration: Duration,
    entries: HashMap<IpAddr, (u32, Option<Instant>)>,
}

/// Per-IP brute-force protection: bans an IP for `ban_duration` after `max_failures` failed logins.
#[derive(Debug, Clone)]
pub struct RateLimiter {
    inner: Arc<Mutex<RateLimiterInner>>,
}

impl RateLimiter {
    pub fn new(max_failures: u32, ban_duration: Duration) -> Self {
        Self {
            inner: Arc::new(Mutex::new(RateLimiterInner {
                max_failures: max_failures.clamp(1, 50),
                ban_duration: ban_duration.max(Duration::from_secs(60)),
                entries: HashMap::new(),
            })),
        }
    }

    pub fn update_policy(&self, max_failures: u32, ban_duration: Duration) {
        let mut inner = self.inner.lock().unwrap();
        inner.max_failures = max_failures.clamp(1, 50);
        inner.ban_duration = ban_duration.max(Duration::from_secs(60));
    }

    pub fn policy(&self) -> (u32, Duration) {
        let inner = self.inner.lock().unwrap();
        (inner.max_failures, inner.ban_duration)
    }

    pub fn is_banned(&self, ip: IpAddr, now: Instant) -> bool {
        let mut inner = self.inner.lock().unwrap();
        if let Some((count, banned_until)) = inner.entries.get_mut(&ip) {
            if let Some(until) = *banned_until {
                if now < until {
                    return true;
                }
                *count = 0;
                *banned_until = None;
            }
        }
        false
    }

    pub fn record_failure(&self, ip: IpAddr, now: Instant) -> bool {
        let mut inner = self.inner.lock().unwrap();
        // Bound memory against IP-flood DoS by pruning expired entries
        if inner.entries.len() > 256 {
            inner
                .entries
                .retain(|_, (_, until)| until.map(|u| now < u).unwrap_or(false));
        }
        let max_failures = inner.max_failures;
        let ban_duration = inner.ban_duration;
        let entry = inner.entries.entry(ip).or_insert((0, None));
        entry.0 = entry.0.saturating_add(1);
        if entry.0 >= max_failures {
            entry.1 = Some(now + ban_duration);
            return true;
        }
        false
    }

    pub fn record_success(&self, ip: IpAddr) {
        let mut inner = self.inner.lock().unwrap();
        inner.entries.remove(&ip);
    }
}

pub fn push_audit(logs: &Arc<Mutex<std::collections::VecDeque<String>>>, msg: &str) {
    let ts = chrono::Local::now().format("%H:%M:%S");
    let line = format!("[{ts}] [AUDIT] {msg}");
    eprintln!("{line}");
    let mut guard = logs.lock().unwrap();
    if guard.len() >= 60 {
        guard.pop_front();
    }
    guard.push_back(line);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    #[test]
    fn rate_limiter_bans_after_max_failures_and_expires() {
        let rl = RateLimiter::new(3, Duration::from_secs(60));
        let ip = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 99));
        let t0 = Instant::now();
        assert!(!rl.is_banned(ip, t0));
        assert!(!rl.record_failure(ip, t0));
        assert!(!rl.record_failure(ip, t0));
        assert!(rl.record_failure(ip, t0));
        assert!(rl.is_banned(ip, t0 + Duration::from_secs(30)));
        assert!(!rl.is_banned(ip, t0 + Duration::from_secs(61)));
    }

    #[test]
    fn ephemeral_tls_and_otp_generate_valid_values() {
        let otp = generate_otp();
        assert_eq!(otp.len(), 8);
        let (_cfg, fp) = build_ephemeral_tls_config("test-host").unwrap();
        assert_eq!(fp.split(':').count(), 32);
    }

    #[test]
    fn ct_eq_bytes_and_audit_ring_buffer_cap() {
        assert!(ct_eq_bytes(b"secret", b"secret"));
        assert!(!ct_eq_bytes(b"secret", b"secreT"));
        assert!(!ct_eq_bytes(b"secret", b"short"));

        let logs = Arc::new(Mutex::new(std::collections::VecDeque::new()));
        for i in 0..75 {
            push_audit(&logs, &format!("event-{i}"));
        }
        let guard = logs.lock().unwrap();
        assert_eq!(guard.len(), 60);
        assert!(guard.back().unwrap().contains("event-74"));
    }

    #[test]
    fn rate_limiter_policy_update_and_success_reset() {
        let rl = RateLimiter::new(5, Duration::from_secs(600));
        rl.update_policy(2, Duration::from_secs(120));
        assert_eq!(rl.policy(), (2, Duration::from_secs(120)));
        let ip = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 5));
        let t0 = Instant::now();
        assert!(!rl.record_failure(ip, t0));
        rl.record_success(ip);
        assert!(!rl.record_failure(ip, t0));
        assert!(rl.record_failure(ip, t0));
    }
}
