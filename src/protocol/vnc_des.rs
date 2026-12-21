use cipher::generic_array::GenericArray;
use cipher::{BlockEncrypt, KeyInit};
use des::Des;

/// Reverses the bit order of a single byte (required by RFB/VNC DES authentication per RFC 6143).
#[inline]
pub fn reverse_bits(b: u8) -> u8 {
    b.reverse_bits()
}

/// Computes the 16-byte VNC authentication response by encrypting the 16-byte challenge
/// with the 8-byte password (zero-padded, bit-reversed per byte) using DES-ECB.
pub fn vnc_des_encrypt_challenge(password: &str, challenge: &[u8; 16]) -> [u8; 16] {
    let mut key = [0u8; 8];
    let pw_bytes = password.as_bytes();
    let len = pw_bytes.len().min(8);
    for i in 0..len {
        key[i] = reverse_bits(pw_bytes[i]);
    }

    let cipher = Des::new(GenericArray::from_slice(&key));
    let mut out = *challenge;
    cipher.encrypt_block(GenericArray::from_mut_slice(&mut out[0..8]));
    cipher.encrypt_block(GenericArray::from_mut_slice(&mut out[8..16]));
    out
}

/// Constant-time comparison of two 16-byte slices.
pub fn ct_eq_16(a: &[u8; 16], b: &[u8; 16]) -> bool {
    let mut diff = 0u8;
    for i in 0..16 {
        diff |= a[i] ^ b[i];
    }
    diff == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn des_challenge_is_deterministic_and_sensitive_to_password() {
        let challenge = [1u8, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16];
        let r1 = vnc_des_encrypt_challenge("A1B2C3D4", &challenge);
        let r2 = vnc_des_encrypt_challenge("A1B2C3D4", &challenge);
        let r3 = vnc_des_encrypt_challenge("A1B2C3D5", &challenge);
        assert!(ct_eq_16(&r1, &r2));
        assert!(!ct_eq_16(&r1, &r3));
    }
}
