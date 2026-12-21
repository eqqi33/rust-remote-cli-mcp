//! End-to-end AES-256-GCM encrypted tunnel endpoint auto-discovery via ntfy (default https://ntfy.sh).
//! The relay server only ever sees an unguessable random topic name and authenticated ciphertext;
//! it cannot read the host/port or spoof endpoints.

use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use rand::RngCore;
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use serde_json::json;

pub const DEFAULT_RENDEZVOUS_URL: &str = "https://ntfy.sh";

pub fn generate_rendezvous_credentials() -> (String, String) {
    let mut topic_bytes = [0u8; 16];
    let mut key_bytes = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut topic_bytes);
    rand::thread_rng().fill_bytes(&mut key_bytes);
    let hex: String = topic_bytes.iter().map(|b| format!("{b:02x}")).collect();
    let topic = format!("rr-{hex}");
    let key_b64 = B64.encode(key_bytes);
    (topic, key_b64)
}

/// Encrypts `{"ip","port","host","ts"}` with AES-256-GCM (AAD = topic) and returns `B64(nonce_12 || ct || tag_16)`.
pub fn encrypt_endpoint_blob(
    topic: &str,
    key_b64: &str,
    host: &str,
    ip: &str,
    port: u16,
) -> Result<String, String> {
    let key_raw = B64
        .decode(key_b64.trim().as_bytes())
        .map_err(|e| format!("decode rendezvous key: {e}"))?;
    let unbound = UnboundKey::new(&AES_256_GCM, &key_raw)
        .map_err(|_| "invalid 32-byte AES-256-GCM key".to_string())?;
    let key = LessSafeKey::new(unbound);

    let mut nonce_bytes = [0u8; 12];
    rand::thread_rng().fill_bytes(&mut nonce_bytes);
    let nonce = Nonce::assume_unique_for_key(nonce_bytes);

    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let payload = json!({
        "ip": ip,
        "port": port,
        "host": host,
        "ts": ts,
    })
    .to_string();

    let mut in_out = payload.into_bytes();
    key.seal_in_place_append_tag(nonce, Aad::from(topic.as_bytes()), &mut in_out)
        .map_err(|_| "AES-256-GCM seal failed".to_string())?;

    let mut wire = Vec::with_capacity(12 + in_out.len());
    wire.extend_from_slice(&nonce_bytes);
    wire.extend_from_slice(&in_out);
    Ok(B64.encode(wire))
}

#[cfg(test)]
pub fn decrypt_endpoint_blob(
    topic: &str,
    key_b64: &str,
    blob_b64: &str,
) -> Result<serde_json::Value, String> {
    let key_raw = B64
        .decode(key_b64.trim().as_bytes())
        .map_err(|e| format!("decode key: {e}"))?;
    let unbound = UnboundKey::new(&AES_256_GCM, &key_raw).map_err(|_| "bad key".to_string())?;
    let key = LessSafeKey::new(unbound);

    let wire = B64
        .decode(blob_b64.trim().as_bytes())
        .map_err(|e| format!("decode blob: {e}"))?;
    if wire.len() < 12 + 16 {
        return Err("blob too short".to_string());
    }
    let nonce = Nonce::try_assume_unique_for_key(&wire[..12]).map_err(|_| "bad nonce")?;
    let mut ct = wire[12..].to_vec();
    let plain = key
        .open_in_place(nonce, Aad::from(topic.as_bytes()), &mut ct)
        .map_err(|_| "AES-256-GCM auth tag failed".to_string())?;
    serde_json::from_slice(plain).map_err(|e| format!("parse json: {e}"))
}

/// Best-effort HTTPS POST of the encrypted tunnel endpoint to `{base_url}/{topic}` using system `curl`.
pub fn publish_encrypted_endpoint(
    base_url: &str,
    topic: &str,
    key_b64: &str,
    host: &str,
    ip: &str,
    port: u16,
) -> Result<(), String> {
    let blob = encrypt_endpoint_blob(topic, key_b64, host, ip, port)?;
    let url = format!("{}/{}", base_url.trim_end_matches('/'), topic.trim());
    let output = Command::new("curl")
        .args([
            "-sS",
            "--fail",
            "--max-time",
            "8",
            "-X",
            "POST",
            "-H",
            "Content-Type: text/plain",
            "--data-raw",
            &blob,
            &url,
        ])
        .output()
        .map_err(|e| format!("curl spawn failed: {e}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("rendezvous publish failed: {}", stderr.trim()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rendezvous_aes_gcm_roundtrip_and_aad_protection() {
        let (topic, key) = generate_rendezvous_credentials();
        assert!(topic.starts_with("rr-"));
        let blob = encrypt_endpoint_blob(&topic, &key, "MY-PC", "abc.pinggy.link", 44123).unwrap();
        let dec = decrypt_endpoint_blob(&topic, &key, &blob).unwrap();
        assert_eq!(dec["ip"], "abc.pinggy.link");
        assert_eq!(dec["port"], 44123);
        assert_eq!(dec["host"], "MY-PC");
        // Wrong topic AAD must fail authentication tag
        assert!(decrypt_endpoint_blob("rr-wrong-topic", &key, &blob).is_err());
    }
}
