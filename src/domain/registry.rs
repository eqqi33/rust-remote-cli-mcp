use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use chrono::Utc;
use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use rand::RngCore;
use rcgen::{CertificateParams, DnType, KeyPair};
use rustls::ServerConfig;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::domain::totp::{build_otpauth_uri, generate_totp_secret_base32};
use crate::infra::network::rendezvous::{DEFAULT_RENDEZVOUS_URL, generate_rendezvous_credentials};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrustedDevice {
    pub device_id: String,
    pub name: String,
    pub ed25519_pubkey_b64: String,
    pub enrolled_at: String,
    pub last_seen: String,
}

pub const DEFAULT_MAX_AUTH_FAILURES: u32 = 5;
pub const DEFAULT_BAN_MINUTES: u64 = 10;

fn default_max_auth_failures() -> u32 {
    DEFAULT_MAX_AUTH_FAILURES
}

fn default_ban_minutes() -> u64 {
    DEFAULT_BAN_MINUTES
}

fn default_rendezvous_url() -> String {
    DEFAULT_RENDEZVOUS_URL.to_string()
}

fn default_language() -> String {
    "id".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PersistedState {
    pub totp_secret_b32: Option<String>,
    pub totp_enrolled_at: Option<String>,
    #[serde(default)]
    pub last_used_totp_step: u64,
    pub tls_cert_der_b64: Option<String>,
    pub tls_key_der_b64: Option<String>,
    pub tls_sha256_fp: Option<String>,
    pub trusted_devices: Vec<TrustedDevice>,
    #[serde(default = "default_max_auth_failures")]
    pub max_auth_failures: u32,
    #[serde(default = "default_ban_minutes")]
    pub ban_minutes: u64,
    #[serde(default = "default_rendezvous_url")]
    pub rendezvous_url: String,
    #[serde(default)]
    pub rendezvous_topic: Option<String>,
    #[serde(default)]
    pub rendezvous_key_b64: Option<String>,
    /// Host-side opt-in lock for remote webcam viewing (default: false; requires Step-Up 2FA too)
    #[serde(default)]
    pub allow_camera: bool,
    /// Host-side opt-in lock for Android mic -> laptop speaker talkback (default: false; requires Step-Up 2FA too)
    #[serde(default)]
    pub allow_talkback: bool,
    /// Preferred CLI language ("id" | "en")
    #[serde(default = "default_language")]
    pub language: String,
}

impl Default for PersistedState {
    fn default() -> Self {
        Self {
            totp_secret_b32: None,
            totp_enrolled_at: None,
            last_used_totp_step: 0,
            tls_cert_der_b64: None,
            tls_key_der_b64: None,
            tls_sha256_fp: None,
            trusted_devices: Vec::new(),
            max_auth_failures: DEFAULT_MAX_AUTH_FAILURES,
            ban_minutes: DEFAULT_BAN_MINUTES,
            rendezvous_url: DEFAULT_RENDEZVOUS_URL.to_string(),
            rendezvous_topic: None,
            rendezvous_key_b64: None,
            allow_camera: false,
            allow_talkback: false,
            language: default_language(),
        }
    }
}

impl PersistedState {
    pub fn ensure_rendezvous(&mut self) -> (String, String, String) {
        if self.rendezvous_url.trim().is_empty() {
            self.rendezvous_url = DEFAULT_RENDEZVOUS_URL.to_string();
        }
        if self.rendezvous_topic.is_none() || self.rendezvous_key_b64.is_none() {
            let (topic, key) = generate_rendezvous_credentials();
            self.rendezvous_topic = Some(topic);
            self.rendezvous_key_b64 = Some(key);
        }
        (
            self.rendezvous_url.clone(),
            self.rendezvous_topic.clone().unwrap(),
            self.rendezvous_key_b64.clone().unwrap(),
        )
    }

    pub fn effective_rate_limit(&self) -> (u32, u64) {
        let max_fails = if self.max_auth_failures == 0 {
            DEFAULT_MAX_AUTH_FAILURES
        } else {
            self.max_auth_failures.clamp(1, 50)
        };
        let ban_mins = if self.ban_minutes == 0 {
            DEFAULT_BAN_MINUTES
        } else {
            self.ban_minutes.clamp(1, 1440)
        };
        (max_fails, ban_mins)
    }
}

#[derive(Debug, Clone)]
pub struct PendingEnrollment {
    pub token: String,
    pub expires_at: Instant,
    pub failed_attempts: u32,
}

pub fn default_state_path() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Ok(custom) = std::env::var("RUST_REMOTE_STATE_DIR") {
            let trimmed = custom.trim();
            if !trimmed.is_empty() {
                return PathBuf::from(trimmed).join("state.dpapi");
            }
        }
        let base = std::env::var("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("."));
        base.join("RustRemoteDesktop").join("state.dpapi")
    }
    #[cfg(target_os = "macos")]
    {
        let home = std::env::var("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("."));
        home.join("Library")
            .join("Application Support")
            .join("RustRemoteDesktop")
            .join("state.json")
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let base = std::env::var("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|_| std::env::var("HOME").map(|h| PathBuf::from(h).join(".config")))
            .unwrap_or_else(|_| PathBuf::from("."));
        base.join("rust-remote-desktop").join("state.json")
    }
}

impl PersistedState {
    pub fn load(path: &Path) -> Self {
        let Ok(raw) = fs::read(path) else {
            return Self::default();
        };
        // Strictly require DPAPI decryption on Windows; never trust tampered plaintext state files
        let Ok(plain) = dpapi_unprotect(&raw) else {
            return Self::default();
        };
        serde_json::from_slice(&plain).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("create state dir: {e}"))?;
        }
        let json = serde_json::to_vec_pretty(self).map_err(|e| format!("serialize state: {e}"))?;
        let protected = dpapi_protect(&json)?;
        let tmp = path.with_extension("dpapi.tmp");
        fs::write(&tmp, &protected).map_err(|e| format!("write temp state: {e}"))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
        }
        fs::rename(&tmp, path).map_err(|e| format!("atomic rename state: {e}"))?;
        Ok(())
    }

    /// Initializes 2FA TOTP if not yet registered (or resets if `force == true`).
    /// Returns `(secret_b32, otpauth_uri, newly_created)`.
    pub fn ensure_totp(&mut self, hostname: &str, force: bool) -> (String, String, bool) {
        if !force {
            if let Some(existing) = &self.totp_secret_b32 {
                let uri = build_otpauth_uri(hostname, "RustRemoteDesktop", existing);
                return (existing.clone(), uri, false);
            }
        }
        let secret = generate_totp_secret_base32();
        let uri = build_otpauth_uri(hostname, "RustRemoteDesktop", &secret);
        self.totp_secret_b32 = Some(secret.clone());
        self.totp_enrolled_at = Some(Utc::now().to_rfc3339());
        (secret, uri, true)
    }

    /// Returns a persistent TLS 1.3 ServerConfig + SHA-256 fingerprint so Android can pin it across restarts.
    #[allow(deprecated)]
    pub fn ensure_tls_config(
        &mut self,
        hostname: &str,
        rotate: bool,
    ) -> Result<(Arc<ServerConfig>, String), String> {
        let provider = Arc::new(rustls::crypto::ring::default_provider());

        let (cert_der, key_der, fp) = if !rotate
            && self.tls_cert_der_b64.is_some()
            && self.tls_key_der_b64.is_some()
            && self.tls_sha256_fp.is_some()
        {
            let c = B64
                .decode(self.tls_cert_der_b64.as_deref().unwrap_or_default())
                .map_err(|e| format!("decode cert: {e}"))?;
            let k = B64
                .decode(self.tls_key_der_b64.as_deref().unwrap_or_default())
                .map_err(|e| format!("decode key: {e}"))?;
            let fp = self.tls_sha256_fp.clone().unwrap_or_default();
            (c, k, fp)
        } else {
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
            let c = cert.der().to_vec();
            let k = key_pair.serialize_der();
            let digest = Sha256::digest(&c);
            let fp = digest
                .iter()
                .map(|b| format!("{b:02X}"))
                .collect::<Vec<_>>()
                .join(":");
            self.tls_cert_der_b64 = Some(B64.encode(&c));
            self.tls_key_der_b64 = Some(B64.encode(&k));
            self.tls_sha256_fp = Some(fp.clone());
            (c, k, fp)
        };

        let cfg = ServerConfig::builder_with_provider(provider)
            .with_protocol_versions(&[&rustls::version::TLS13])
            .map_err(|e| format!("rustls TLS 1.3: {e}"))?
            .with_no_client_auth()
            .with_single_cert(
                vec![CertificateDer::from(cert_der)],
                PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key_der)),
            )
            .map_err(|e| format!("rustls ServerConfig: {e}"))?;

        Ok((Arc::new(cfg), fp))
    }

    pub fn register_device(
        &mut self,
        device_id: String,
        name: String,
        ed25519_pubkey_b64: String,
    ) -> Result<TrustedDevice, String> {
        let clean_id = device_id.trim().to_string();
        if clean_id.is_empty()
            || clean_id.len() > 64
            || !clean_id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return Err("Invalid device_id format".to_string());
        }
        let clean_name: String = name
            .chars()
            .filter(|c| !c.is_control())
            .take(64)
            .collect::<String>()
            .trim()
            .to_string();
        let clean_name = if clean_name.is_empty() {
            "Android Device".to_string()
        } else {
            clean_name
        };

        let key_bytes = B64
            .decode(ed25519_pubkey_b64.trim())
            .map_err(|e| format!("invalid base64 pubkey: {e}"))?;
        let key_arr: [u8; 32] = key_bytes
            .try_into()
            .map_err(|_| "Ed25519 public key must be exactly 32 bytes".to_string())?;
        let _ = VerifyingKey::from_bytes(&key_arr)
            .map_err(|e| format!("invalid Ed25519 public key: {e}"))?;

        let now = Utc::now().to_rfc3339();
        self.trusted_devices.retain(|d| d.device_id != clean_id);
        let dev = TrustedDevice {
            device_id: clean_id,
            name: clean_name,
            ed25519_pubkey_b64: ed25519_pubkey_b64.trim().to_string(),
            enrolled_at: now.clone(),
            last_seen: now,
        };
        self.trusted_devices.push(dev.clone());
        Ok(dev)
    }

    /// Verifies an Ed25519 Proof-of-Possession signature against a raw base64 public key (used during enrollment).
    pub fn verify_raw_ed25519_pop(
        ed25519_pubkey_b64: &str,
        message: &[u8],
        sig_b64: &str,
    ) -> Result<(), String> {
        let key_bytes = B64
            .decode(ed25519_pubkey_b64.trim())
            .map_err(|_| "Invalid base64 public key".to_string())?;
        let key_arr: [u8; 32] = key_bytes
            .try_into()
            .map_err(|_| "Ed25519 public key must be 32 bytes".to_string())?;
        let vk = VerifyingKey::from_bytes(&key_arr)
            .map_err(|_| "Invalid Ed25519 public key".to_string())?;
        let sig_bytes = B64
            .decode(sig_b64.trim())
            .map_err(|_| "Invalid base64 signature".to_string())?;
        let sig_arr: [u8; 64] = sig_bytes
            .try_into()
            .map_err(|_| "Ed25519 signature must be 64 bytes".to_string())?;
        let sig = Signature::from_bytes(&sig_arr);
        vk.verify(message, &sig)
            .map_err(|_| "Ed25519 Proof-of-Possession signature invalid".to_string())
    }

    pub fn revoke_device(&mut self, device_id: &str) -> bool {
        let before = self.trusted_devices.len();
        self.trusted_devices.retain(|d| d.device_id != device_id);
        self.trusted_devices.len() < before
    }

    pub fn verify_device_signature(
        &mut self,
        device_id: &str,
        nonce: &[u8],
        sig_b64: &str,
    ) -> Result<String, String> {
        let dev = self
            .trusted_devices
            .iter_mut()
            .find(|d| d.device_id == device_id)
            .ok_or_else(|| "Device is not enrolled / trusted".to_string())?;

        let key_bytes = B64
            .decode(dev.ed25519_pubkey_b64.trim())
            .map_err(|_| "Corrupted stored public key".to_string())?;
        let key_arr: [u8; 32] = key_bytes
            .try_into()
            .map_err(|_| "Invalid stored public key length".to_string())?;
        let vk = VerifyingKey::from_bytes(&key_arr)
            .map_err(|_| "Invalid stored Ed25519 key".to_string())?;

        let sig_bytes = B64
            .decode(sig_b64.trim())
            .map_err(|_| "Invalid base64 signature".to_string())?;
        let sig_arr: [u8; 64] = sig_bytes
            .try_into()
            .map_err(|_| "Ed25519 signature must be 64 bytes".to_string())?;
        let sig = Signature::from_bytes(&sig_arr);

        vk.verify(nonce, &sig)
            .map_err(|_| "Device signature verification failed".to_string())?;

        dev.last_seen = Utc::now().to_rfc3339();
        Ok(dev.name.clone())
    }
}

pub fn create_pending_enrollment(ttl_secs: u64) -> PendingEnrollment {
    let mut b = [0u8; 16];
    rand::thread_rng().fill_bytes(&mut b);
    PendingEnrollment {
        token: B64.encode(b),
        expires_at: Instant::now() + Duration::from_secs(ttl_secs),
        failed_attempts: 0,
    }
}

#[cfg(target_os = "windows")]
fn dpapi_protect(plain: &[u8]) -> Result<Vec<u8>, String> {
    use windows::Win32::Foundation::LocalFree;
    use windows::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_LOCAL_MACHINE, CRYPTPROTECT_UI_FORBIDDEN,
        CryptProtectData,
    };

    let mut flags = CRYPTPROTECT_UI_FORBIDDEN;
    if std::env::var("RUST_REMOTE_DPAPI_MACHINE").ok().as_deref() == Some("1") {
        flags |= CRYPTPROTECT_LOCAL_MACHINE;
    }

    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: plain.len() as u32,
        pbData: plain.as_ptr() as *mut u8,
    };
    let mut out_blob = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptProtectData(
            &in_blob,
            None,
            None,
            None,
            None,
            flags,
            &mut out_blob,
        )
        .map_err(|e| format!("CryptProtectData: {e}"))?;
        let slice = std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize);
        let result = slice.to_vec();
        let _ = LocalFree(windows::Win32::Foundation::HLOCAL(out_blob.pbData as _));
        Ok(result)
    }
}

#[cfg(target_os = "windows")]
fn dpapi_unprotect(cipher: &[u8]) -> Result<Vec<u8>, String> {
    use windows::Win32::Foundation::LocalFree;
    use windows::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptUnprotectData,
    };

    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: cipher.len() as u32,
        pbData: cipher.as_ptr() as *mut u8,
    };
    let mut out_blob = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptUnprotectData(
            &in_blob,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
        .map_err(|e| format!("CryptUnprotectData: {e}"))?;
        let slice = std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize);
        let result = slice.to_vec();
        let _ = LocalFree(windows::Win32::Foundation::HLOCAL(out_blob.pbData as _));
        Ok(result)
    }
}

#[cfg(not(target_os = "windows"))]
fn dpapi_protect(plain: &[u8]) -> Result<Vec<u8>, String> {
    Ok(plain.to_vec())
}

#[cfg(not(target_os = "windows"))]
fn dpapi_unprotect(cipher: &[u8]) -> Result<Vec<u8>, String> {
    Ok(cipher.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    #[test]
    fn device_enrollment_ed25519_sign_and_revoke() {
        let mut state = PersistedState::default();
        let mut seed = [0u8; 32];
        rand::thread_rng().fill_bytes(&mut seed);
        let sk = SigningKey::from_bytes(&seed);
        let pk_b64 = B64.encode(sk.verifying_key().to_bytes());

        state
            .register_device("dev-android-1".into(), "Pixel 9".into(), pk_b64)
            .unwrap();

        let nonce = b"random-32-byte-challenge-nonce!!";
        let sig = sk.sign(nonce);
        let sig_b64 = B64.encode(sig.to_bytes());

        let name = state
            .verify_device_signature("dev-android-1", nonce, &sig_b64)
            .unwrap();
        assert_eq!(name, "Pixel 9");
        assert!(state
            .verify_device_signature("dev-android-1", b"wrong-nonce", &sig_b64)
            .is_err());

        assert!(state.revoke_device("dev-android-1"));
        assert!(state
            .verify_device_signature("dev-android-1", nonce, &sig_b64)
            .is_err());
    }
}
