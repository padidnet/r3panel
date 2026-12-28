//! RFC 6238 TOTP (HMAC-SHA1, 30-second steps, 6 digits) and base32 helpers.
//!
//! Kept dependency-free and pure so the same validation is shared by the API,
//! CLI and tests. Replay protection is enforced by callers comparing the
//! returned time step against the stored last-used step.

use crate::token;

/// Time step in seconds.
pub const STEP_SECONDS: i64 = 30;
/// Number of digits in generated codes.
pub const DIGITS: u32 = 6;
/// Generated raw TOTP secret length in bytes (160 bits).
pub const SECRET_BYTES: usize = 20;
/// Recovery codes issued when TOTP is enabled.
pub const RECOVERY_CODE_COUNT: usize = 8;
/// Recovery code length after normalization (10 hex characters).
pub const RECOVERY_CODE_LEN: usize = 10;

const BASE32_ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

/// Generate a random 160-bit TOTP secret.
pub fn generate_secret() -> Result<Vec<u8>, String> {
    token::random_bytes(SECRET_BYTES).map_err(|error| format!("random secret: {error}"))
}

/// Encode bytes as RFC 4648 base32 without padding.
pub fn encode_base32(bytes: &[u8]) -> String {
    let mut out = String::new();
    let mut buffer: u32 = 0;
    let mut bits = 0u32;
    for &byte in bytes {
        buffer = (buffer << 8) | u32::from(byte);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            let index = ((buffer >> bits) & 0x1f) as usize;
            out.push(BASE32_ALPHABET[index] as char);
        }
    }
    if bits > 0 {
        let index = ((buffer << (5 - bits)) & 0x1f) as usize;
        out.push(BASE32_ALPHABET[index] as char);
    }
    out
}

/// Decode RFC 4648 base32 without padding. Case-insensitive; rejects noise.
pub fn decode_base32(text: &str) -> Option<Vec<u8>> {
    let normalized: Vec<u8> = text
        .bytes()
        .filter(|byte| !byte.is_ascii_whitespace())
        .map(|byte| byte.to_ascii_uppercase())
        .collect();
    if normalized.is_empty() || normalized.iter().any(|byte| *byte == b'=') {
        return None;
    }
    let mut out = Vec::new();
    let mut buffer: u32 = 0;
    let mut bits = 0u32;
    for byte in normalized {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'2'..=b'7' => byte - b'2' + 26,
            _ => return None,
        };
        buffer = (buffer << 5) | u32::from(value);
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push(((buffer >> bits) & 0xff) as u8);
        }
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

/// Build the `otpauth://` URI for authenticator apps.
pub fn otpauth_uri(issuer: &str, account: &str, secret: &[u8]) -> String {
    format!(
        "otpauth://totp/{}:{}?secret={}&issuer={}&algorithm=SHA1&digits={}&period={}",
        issuer,
        account,
        encode_base32(secret),
        issuer,
        DIGITS,
        STEP_SECONDS
    )
}

fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h0: u32 = 0x6745_2301;
    let mut h1: u32 = 0xefcd_ab89;
    let mut h2: u32 = 0x98ba_dcfe;
    let mut h3: u32 = 0x1032_5476;
    let mut h4: u32 = 0xc3d2_e1f0;
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut message = data.to_vec();
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in message.chunks_exact(64) {
        let mut w = [0u32; 80];
        for (index, word) in chunk.chunks_exact(4).enumerate() {
            w[index] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for index in 16..80 {
            w[index] = (w[index - 3] ^ w[index - 8] ^ w[index - 14] ^ w[index - 16]).rotate_left(1);
        }
        let (mut a, mut b, mut c, mut d, mut e) = (h0, h1, h2, h3, h4);
        for (index, word) in w.iter().enumerate() {
            let (f, k) = match index {
                0..=19 => ((b & c) | ((!b) & d), 0x5a82_7999),
                20..=39 => (b ^ c ^ d, 0x6ed9_eba1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8f1b_bcdc),
                _ => (b ^ c ^ d, 0xca62_c1d6),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(*word);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        h0 = h0.wrapping_add(a);
        h1 = h1.wrapping_add(b);
        h2 = h2.wrapping_add(c);
        h3 = h3.wrapping_add(d);
        h4 = h4.wrapping_add(e);
    }
    let mut out = [0u8; 20];
    for (index, word) in [h0, h1, h2, h3, h4].into_iter().enumerate() {
        out[index * 4..index * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

fn hmac_sha1(key: &[u8], message: &[u8]) -> [u8; 20] {
    let mut block = [0u8; 64];
    if key.len() > 64 {
        block[..20].copy_from_slice(&sha1(key));
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let mut inner = Vec::with_capacity(64 + message.len());
    for byte in block {
        inner.push(byte ^ 0x36);
    }
    inner.extend_from_slice(message);
    let inner_hash = sha1(&inner);
    let mut outer = Vec::with_capacity(84);
    for byte in block {
        outer.push(byte ^ 0x5c);
    }
    outer.extend_from_slice(&inner_hash);
    sha1(&outer)
}

/// HOTP code for a raw secret and counter.
pub fn hotp(secret: &[u8], counter: u64, digits: u32) -> String {
    let digest = hmac_sha1(secret, &counter.to_be_bytes());
    let offset = (digest[19] & 0x0f) as usize;
    let binary = ((u32::from(digest[offset]) & 0x7f) << 24)
        | (u32::from(digest[offset + 1]) << 16)
        | (u32::from(digest[offset + 2]) << 8)
        | u32::from(digest[offset + 3]);
    let modulus = 10u32.pow(digits);
    format!("{:0width$}", binary % modulus, width = digits as usize)
}

/// TOTP code for a raw secret at a Unix timestamp.
pub fn totp_at(secret: &[u8], unix_time: u64, digits: u32) -> String {
    hotp(secret, unix_time / STEP_SECONDS as u64, digits)
}

/// Verify a 6-digit code within a ±1 step window, returning the matched step
/// when it is newer than `last_step`.
pub fn verify(secret: &[u8], code: &str, unix_time: i64, last_step: i64) -> Option<i64> {
    let code = code.trim();
    if code.len() != DIGITS as usize || !code.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let current_step = unix_time.div_euclid(STEP_SECONDS);
    for offset in [0_i64, -1, 1] {
        let step = current_step + offset;
        if step <= last_step || step < 0 {
            continue;
        }
        let expected = hotp(secret, step as u64, DIGITS);
        if crate::auth::constant_time_eq(code.as_bytes(), expected.as_bytes()) {
            return Some(step);
        }
    }
    None
}

/// Generate one formatted recovery code (`XXXXX-XXXXX`).
pub fn generate_recovery_code() -> Result<String, String> {
    let raw = token::random_hex(5)
        .map_err(|error| format!("random recovery code: {error}"))?
        .to_ascii_uppercase();
    Ok(format!("{}-{}", &raw[..5], &raw[5..]))
}

/// Normalize a recovery code and return its storage hash.
pub fn recovery_code_hash(input: &str) -> Option<Vec<u8>> {
    let normalized: String = input
        .chars()
        .filter(|ch| !ch.is_ascii_whitespace() && *ch != '-')
        .map(|ch| ch.to_ascii_uppercase())
        .collect();
    if normalized.len() != RECOVERY_CODE_LEN
        || !normalized.bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        return None;
    }
    Some(crate::auth::token_hash(&normalized))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base32_matches_rfc4648_vectors() {
        assert_eq!(encode_base32(b"foobar"), "MZXW6YTBOI");
        assert_eq!(decode_base32("MZXW6YTBOI").unwrap(), b"foobar");
        assert_eq!(decode_base32("mzxw 6ytb oi").unwrap(), b"foobar");
        assert!(decode_base32("MZXW6===").is_none());
        assert!(decode_base32("!!!!").is_none());
    }

    #[test]
    fn hotp_and_totp_match_rfc_vectors() {
        let secret = b"12345678901234567890";
        assert_eq!(encode_base32(secret), "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ");
        assert_eq!(hotp(secret, 0, 6), "755224");
        assert_eq!(hotp(secret, 1, 6), "287082");
        assert_eq!(totp_at(secret, 59, 8), "94287082");
        assert_eq!(totp_at(secret, 59, 6), "287082");
        assert_eq!(totp_at(secret, 1_111_111_109, 6), "081804");
        assert_eq!(
            hmac_sha1(b"key", b"The quick brown fox jumps over the lazy dog").len(),
            20
        );
    }

    #[test]
    fn verify_accepts_window_and_rejects_replay() {
        let secret = b"12345678901234567890";
        let now = 1_234_567_890_i64;
        let step = now.div_euclid(STEP_SECONDS);
        let code = hotp(secret, step as u64, DIGITS);
        assert_eq!(verify(secret, &code, now, step - 1), Some(step));
        assert_eq!(verify(secret, &code, now, step), None);
        let next = hotp(secret, (step + 1) as u64, DIGITS);
        assert_eq!(verify(secret, &next, now, step), Some(step + 1));
        assert_eq!(verify(secret, "abcdef", now, -1), None);
        assert_eq!(verify(secret, "000000", now, -1), None);
    }

    #[test]
    fn recovery_codes_are_formatted_and_hashed() {
        let code = generate_recovery_code().unwrap();
        assert_eq!(code.len(), 11);
        assert_eq!(code.as_bytes()[5], b'-');
        let hash = recovery_code_hash(&code).unwrap();
        assert_eq!(hash.len(), 32);
        let lower = code.to_ascii_lowercase().replace('-', " ");
        assert_eq!(recovery_code_hash(&lower).unwrap(), hash);
        assert!(recovery_code_hash("short").is_none());
    }
}
