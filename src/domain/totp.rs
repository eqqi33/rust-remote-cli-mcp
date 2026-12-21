use std::collections::HashSet;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use data_encoding::BASE32_NOPAD;
use flate2::Compression;
use flate2::write::ZlibEncoder;
use hmac::{Hmac, Mac};
use qrcode::QrCode;
use rand::RngCore;
use sha1::Sha1;

type HmacSha1 = Hmac<Sha1>;

pub const TOTP_PERIOD_SECS: u64 = 30;

/// Generates a 20-byte cryptographically random TOTP secret encoded as Base32 (no padding).
pub fn generate_totp_secret_base32() -> String {
    let mut raw = [0u8; 20];
    rand::thread_rng().fill_bytes(&mut raw);
    BASE32_NOPAD.encode(&raw)
}

/// Builds a standard `otpauth://totp/...` URI compatible with Google Authenticator, Aegis, 1Password, and our Android app.
pub fn build_otpauth_uri(account: &str, issuer: &str, secret_b32: &str) -> String {
    let enc_issuer = issuer.replace(' ', "%20");
    let enc_acc = account.replace(' ', "%20");
    format!(
        "otpauth://totp/{enc_issuer}:{enc_acc}?secret={secret_b32}&issuer={enc_issuer}&algorithm=SHA1&digits=6&period={TOTP_PERIOD_SECS}"
    )
}

/// Renders a compact UTF-8 half-block QR code for terminal display.
pub fn render_qr_ascii(data: &str) -> String {
    let Ok(code) = QrCode::new(data.as_bytes()) else {
        return String::new();
    };
    let w = code.width();
    let mut out = String::new();
    let is_dark = |x: isize, y: isize| -> bool {
        if x < 0 || y < 0 || x >= w as isize || y >= w as isize {
            false
        } else {
            code[(x as usize, y as usize)] == qrcode::Color::Dark
        }
    };

    let mut y: isize = -1;
    while y <= w as isize {
        for x in -1..=(w as isize) {
            let top = is_dark(x, y);
            let bot = is_dark(x, y + 1);
            let ch = match (top, bot) {
                (true, true) => '█',
                (true, false) => '▀',
                (false, true) => '▄',
                (false, false) => ' ',
            };
            out.push(ch);
        }
        out.push('\n');
        y += 2;
    }
    out
}

/// Renders a crisp, scannable grayscale PNG QR code with a 4-module white quiet zone (zero extra crates).
pub fn write_qr_png(data: &str, out_path: &Path, module_px: u32) -> Result<String, String> {
    let code = QrCode::new(data.as_bytes()).map_err(|e| format!("qr encode: {e}"))?;
    let w = code.width() as u32;
    let pad = 4u32;
    let scale = module_px.clamp(4, 24);
    let img_w = (w + pad * 2) * scale;
    let img_h = img_w;

    let mut raw = Vec::with_capacity((img_h * (1 + img_w)) as usize);
    for y in 0..img_h {
        raw.push(0u8); // PNG filter: None
        let my = (y / scale) as i32 - pad as i32;
        for x in 0..img_w {
            let mx = (x / scale) as i32 - pad as i32;
            let dark = mx >= 0
                && my >= 0
                && (mx as u32) < w
                && (my as u32) < w
                && code[(mx as usize, my as usize)] == qrcode::Color::Dark;
            raw.push(if dark { 0u8 } else { 255u8 });
        }
    }

    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder
        .write_all(&raw)
        .map_err(|e| format!("zlib write: {e}"))?;
    let idat = encoder.finish().map_err(|e| format!("zlib finish: {e}"))?;

    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&img_w.to_be_bytes());
    ihdr[4..8].copy_from_slice(&img_h.to_be_bytes());
    ihdr[8] = 8; // 8-bit depth
    ihdr[9] = 0; // grayscale

    let mut png = Vec::with_capacity(idat.len() + 64);
    png.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);
    push_png_chunk(&mut png, b"IHDR", &ihdr);
    push_png_chunk(&mut png, b"IDAT", &idat);
    push_png_chunk(&mut png, b"IEND", &[]);

    if let Some(parent) = out_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| format!("create qr dir: {e}"))?;
        }
    }
    fs::write(out_path, &png).map_err(|e| format!("write qr png: {e}"))?;
    Ok(out_path.display().to_string())
}

fn push_png_chunk(dst: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    dst.extend_from_slice(&(data.len() as u32).to_be_bytes());
    dst.extend_from_slice(kind);
    dst.extend_from_slice(data);
    let mut crc = 0xFFFF_FFFFu32;
    for &b in kind.iter().chain(data.iter()) {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & (0u32.wrapping_sub(crc & 1)));
        }
    }
    dst.extend_from_slice(&(!crc).to_be_bytes());
}

/// Computes the 6-digit RFC 6238 TOTP code for a given Base32 secret and Unix timestamp.
pub fn compute_totp(secret_b32: &str, unix_secs: u64) -> Result<String, String> {
    let clean: String = secret_b32
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '=')
        .map(|c| c.to_ascii_uppercase())
        .collect();
    let key = BASE32_NOPAD
        .decode(clean.as_bytes())
        .map_err(|e| format!("invalid base32 TOTP secret: {e}"))?;

    let counter = unix_secs / TOTP_PERIOD_SECS;
    let mut mac = HmacSha1::new_from_slice(&key).map_err(|e| format!("hmac init: {e}"))?;
    mac.update(&counter.to_be_bytes());
    let digest = mac.finalize().into_bytes();

    let offset = (digest[19] & 0x0f) as usize;
    let binary = ((u32::from(digest[offset] & 0x7f)) << 24)
        | ((u32::from(digest[offset + 1])) << 16)
        | ((u32::from(digest[offset + 2])) << 8)
        | u32::from(digest[offset + 3]);

    let code = binary % 1_000_000;
    Ok(format!("{code:06}"))
}

fn ct_eq_str(a: &str, b: &str) -> bool {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    if ab.len() != bb.len() {
        return false;
    }
    let mut diff = 0u8;
    for i in 0..ab.len() {
        diff |= ab[i] ^ bb[i];
    }
    diff == 0
}

/// Outcome of RFC 6238 TOTP verification with single-use anti-replay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TotpCheck {
    /// Code is valid and fresh; carries the matched time step.
    Valid(u64),
    /// Code matches a recent ±30s window but was already consumed (caller should wait for next 30s code, no brute-force penalty).
    Reused,
    /// Code is malformed or does not match any ±30s window.
    Invalid,
}

/// Verifies TOTP codes with ±1 time-step (±30s) clock drift tolerance AND single-use anti-replay.
#[derive(Default, Clone)]
pub struct TotpVerifier {
    used_steps: Arc<Mutex<HashSet<u64>>>,
}

impl TotpVerifier {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn verify_now(&self, secret_b32: &str, code: &str) -> bool {
        matches!(
            self.verify_now_with_floor(secret_b32, code, 0),
            TotpCheck::Valid(_)
        )
    }

    /// Verifies TOTP strictly enforcing `step > min_step_exclusive` (monotonic anti-replay across restarts).
    /// Distinguishes `Reused` (already-consumed valid code) from `Invalid` (wrong code).
    pub fn verify_now_with_floor(
        &self,
        secret_b32: &str,
        code: &str,
        min_step_exclusive: u64,
    ) -> TotpCheck {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        self.verify_at_with_floor(secret_b32, code, now, min_step_exclusive)
    }

    #[cfg(test)]
    pub fn verify_at(&self, secret_b32: &str, code: &str, unix_secs: u64) -> bool {
        matches!(
            self.verify_at_with_floor(secret_b32, code, unix_secs, 0),
            TotpCheck::Valid(_)
        )
    }

    pub fn verify_at_with_floor(
        &self,
        secret_b32: &str,
        code: &str,
        unix_secs: u64,
        min_step_exclusive: u64,
    ) -> TotpCheck {
        let trimmed = code.trim();
        if trimmed.len() != 6 || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
            return TotpCheck::Invalid;
        }
        let base_step = unix_secs / TOTP_PERIOD_SECS;
        let mut used = self.used_steps.lock().unwrap();
        // Prune stale replay entries older than 5 steps
        used.retain(|&s| s + 5 >= base_step);

        let mut saw_reused = false;
        for delta in [-1i64, 0, 1] {
            let step = (base_step as i64 + delta).max(0) as u64;
            if let Ok(expected) = compute_totp(secret_b32, step * TOTP_PERIOD_SECS) {
                if ct_eq_str(trimmed, &expected) {
                    if step <= min_step_exclusive || used.contains(&step) {
                        saw_reused = true;
                        continue;
                    }
                    used.insert(step);
                    return TotpCheck::Valid(step);
                }
            }
        }
        if saw_reused {
            TotpCheck::Reused
        } else {
            TotpCheck::Invalid
        }
    }

    /// Returns valid TOTP codes for the current ±30s window (used by RFB DES challenge verification).
    pub fn current_valid_codes(&self, secret_b32: &str) -> Vec<String> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let base_step = now / TOTP_PERIOD_SECS;
        let used = self.used_steps.lock().unwrap();
        let mut out = Vec::new();
        for delta in [-1i64, 0, 1] {
            let step = (base_step as i64 + delta).max(0) as u64;
            if used.contains(&step) {
                continue;
            }
            if let Ok(code) = compute_totp(secret_b32, step * TOTP_PERIOD_SECS) {
                out.push(code);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc6238_totp_verifies_and_blocks_replay() {
        let secret = generate_totp_secret_base32();
        let t = 1_700_000_010u64;
        let code = compute_totp(&secret, t).unwrap();
        assert_eq!(code.len(), 6);

        let verifier = TotpVerifier::new();
        // First use succeeds
        assert!(verifier.verify_at(&secret, &code, t));
        // Replay in same 30s window is rejected
        assert!(!verifier.verify_at(&secret, &code, t + 5));
        // Wrong code rejected
        assert!(!verifier.verify_at(&secret, "000000", t + 35));
    }

    #[test]
    fn monotonic_floor_blocks_replay_across_restarts() {
        let secret = generate_totp_secret_base32();
        let t = 1_700_000_010u64;
        let code = compute_totp(&secret, t).unwrap();
        let v1 = TotpVerifier::new();
        let TotpCheck::Valid(step) = v1.verify_at_with_floor(&secret, &code, t, 0) else {
            panic!("expected Valid TOTP");
        };
        // Fresh verifier (simulating process restart) distinguishes Reused vs Invalid
        let v2 = TotpVerifier::new();
        assert_eq!(
            v2.verify_at_with_floor(&secret, &code, t + 5, step),
            TotpCheck::Reused
        );
        assert_eq!(
            v2.verify_at_with_floor(&secret, "000000", t + 5, step),
            TotpCheck::Invalid
        );
        // Next 30s step succeeds
        let next_code = compute_totp(&secret, t + 30).unwrap();
        assert!(matches!(
            v2.verify_at_with_floor(&secret, &next_code, t + 30, step),
            TotpCheck::Valid(_)
        ));
    }

    #[test]
    fn write_qr_png_outputs_valid_png_file() {
        let tmp = std::env::temp_dir().join(format!("rust-remote-qr-test-{}.png", std::process::id()));
        let saved = write_qr_png("otpauth://totp/Test:PC?secret=JBSWY3DPEHPK3PXP", &tmp, 8).unwrap();
        assert!(!saved.is_empty());
        let bytes = fs::read(&tmp).unwrap();
        assert_eq!(&bytes[0..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
        let _ = fs::remove_file(&tmp);
    }
}
