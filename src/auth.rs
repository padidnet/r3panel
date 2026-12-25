//! Panel authentication primitives.
//!
//! Passwords are argon2id PHC strings. Session and CSRF tokens are 256-bit
//! random values; only the session token is stored, hashed with SHA-256.

use argon2::{
    password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
    Argon2,
};
use sha2::{Digest, Sha256};

use crate::token;

/// Session cookie name. The `__Host-` prefix requires `Secure`, `Path=/` and
/// no `Domain`, so a subdomain cannot set it.
pub const SESSION_COOKIE: &str = "__Host-r3panel";
/// Idle lifetime.
pub const IDLE_SECONDS: i64 = 12 * 60 * 60;
/// Absolute lifetime, even with activity.
pub const ABSOLUTE_SECONDS: i64 = 7 * 24 * 60 * 60;
/// Maximum password length, in bytes.
pub const MAX_PASSWORD: usize = 1024;

/// Hash a password with argon2id and a fresh salt.
pub fn hash_password(password: &str) -> Result<String, String> {
    let bytes = token::random_bytes(16).map_err(|error| format!("password salt: {error}"))?;
    let salt = SaltString::encode_b64(&bytes).map_err(|error| format!("password salt: {error}"))?;
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|hash| hash.to_string())
        .map_err(|error| format!("password hash: {error}"))
}

/// Verify a password against an argon2id PHC string.
pub fn verify_password(hash: &str, password: &str) -> bool {
    PasswordHash::new(hash).ok().is_some_and(|parsed| {
        Argon2::default()
            .verify_password(password.as_bytes(), &parsed)
            .is_ok()
    })
}

/// Lowercase hex encoding.
pub fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// Decode lowercase or uppercase hex, rejecting odd lengths and non-hex.
pub fn decode_hex(text: &str) -> Option<Vec<u8>> {
    if text.len() % 2 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(text.len() / 2);
    for pair in text.as_bytes().chunks(2) {
        let high = hex_digit(pair[0])?;
        let low = hex_digit(pair[1])?;
        out.push(high << 4 | low);
    }
    Some(out)
}

fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Compare two byte strings without an early exit.
pub fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut difference = 0u8;
    for (a, b) in left.iter().zip(right) {
        difference |= a ^ b;
    }
    difference == 0
}

/// Parse an HTTP Basic `Authorization` header into username and password.
pub fn parse_basic(header: &str) -> Option<(String, String)> {
    let header = header.trim();
    let (scheme, encoded) = header.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("basic") || encoded.is_empty() || encoded.contains(' ') {
        return None;
    }
    let bytes = crate::base64::decode(encoded)?;
    if bytes.len() > 4096 + MAX_PASSWORD {
        return None;
    }
    let text = String::from_utf8(bytes).ok()?;
    let (username, password) = text.split_once(':')?;
    if username.is_empty()
        || username.len() > 128
        || password.len() > MAX_PASSWORD
        || username.chars().any(char::is_control)
    {
        return None;
    }
    Some((username.to_string(), password.to_string()))
}

/// SHA-256 of a session token.
pub fn token_hash(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}

/// A new session token as lowercase hex.
pub fn new_token() -> Result<String, String> {
    token::random_hex(32).map_err(|error| format!("random token: {error}"))
}

/// A new CSRF token.
pub fn new_csrf() -> Result<Vec<u8>, String> {
    token::random_bytes(32).map_err(|error| format!("random csrf: {error}"))
}

/// Normalize and validate a panel username.
pub fn validate_username(name: &str) -> Result<String, String> {
    let name = name.trim().to_ascii_lowercase();
    let valid = (2..=32).contains(&name.len())
        && name.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_' || byte == b'-'
        })
        && name
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric);
    if valid {
        Ok(name)
    } else {
        Err("username must be 2-32 lowercase letters, digits, `_` or `-`".to_string())
    }
}

/// Validate a new password with the default 12-character minimum.
pub fn validate_password(password: &str) -> Result<(), String> {
    validate_password_with_policy(password, false)
}

/// Validate a new password, optionally bypassing only the 12-character
/// minimum for an explicit weak-password user-creation override.
pub fn validate_password_with_policy(password: &str, allow_weak: bool) -> Result<(), String> {
    let length = password.chars().count();
    if !allow_weak && length < 12 {
        return Err("password must be at least 12 characters".to_string());
    }
    if allow_weak && length == 0 {
        return Err("password must not be empty".to_string());
    }
    if password.len() > MAX_PASSWORD {
        return Err(format!("password must be at most {MAX_PASSWORD} bytes"));
    }
    if password
        .bytes()
        .any(|byte| byte == 0 || byte == b'\n' || byte == b'\r')
    {
        return Err("password must not contain newline, carriage return or NUL".to_string());
    }
    Ok(())
}

/// Validate the role string.
pub fn validate_role(role: &str) -> Result<(), String> {
    match role {
        "root" | "user" => Ok(()),
        _ => Err("role must be `root` or `user`".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_round_trip() {
        let hash = hash_password("correct horse battery").unwrap();
        assert!(hash.starts_with("$argon2id$"));
        assert!(verify_password(&hash, "correct horse battery"));
        assert!(!verify_password(&hash, "wrong horse battery"));
        assert!(!verify_password("not a phc string", "anything"));
    }

    #[test]
    fn hex_round_trips_and_rejects_noise() {
        let bytes = [0u8, 15, 16, 255];
        assert_eq!(hex(&bytes), "000f10ff");
        assert_eq!(decode_hex("000f10ff").unwrap(), bytes);
        assert_eq!(decode_hex("000F10FF").unwrap(), bytes);
        assert!(decode_hex("0").is_none());
        assert!(decode_hex("zz").is_none());
    }

    #[test]
    fn comparison_is_length_safe() {
        assert!(constant_time_eq(b"abc", b"abc"));
        assert!(!constant_time_eq(b"abc", b"abd"));
        assert!(!constant_time_eq(b"abc", b"ab"));
    }

    #[test]
    fn usernames_are_normalized_and_bounded() {
        assert_eq!(validate_username(" Shop-1 ").unwrap(), "shop-1");
        for bad in ["a", "-shop", "shop/1", "shop name"] {
            assert!(validate_username(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn passwords_and_roles_are_bounded() {
        assert!(validate_password("123456789012").is_ok());
        assert!(validate_password("short").is_err());
        assert!(validate_password("123456789012\n").is_err());
        assert!(validate_password(&"x".repeat(MAX_PASSWORD + 1)).is_err());
        assert!(validate_password_with_policy("short", false).is_err());
        assert!(validate_password_with_policy("short", true).is_ok());
        assert!(validate_password_with_policy("", true).is_err());
        assert!(validate_password_with_policy("bad\n", true).is_err());
        assert!(validate_password_with_policy(&"x".repeat(MAX_PASSWORD + 1), true).is_err());
        assert!(validate_role("root").is_ok());
        assert!(validate_role("admin").is_err());
    }

    #[test]
    fn basic_authorization_is_strictly_decoded() {
        let encoded = crate::base64::encode_unpadded(b"admin:correct:horse");
        let mut padded = encoded;
        while padded.len() % 4 != 0 {
            padded.push('=');
        }
        assert_eq!(
            parse_basic(&format!("Basic {padded}")),
            Some(("admin".to_string(), "correct:horse".to_string()))
        );
        assert_eq!(
            parse_basic(&format!("basic {padded}")),
            Some(("admin".to_string(), "correct:horse".to_string()))
        );
        for bad in [
            "Bearer abc".to_string(),
            "Basic".to_string(),
            "Basic !!!!".to_string(),
            "Basic YWRtaW4=".to_string(),
        ] {
            assert!(parse_basic(&bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn tokens_are_unique_and_hash_to_32_bytes() {
        let first = new_token().unwrap();
        let second = new_token().unwrap();
        assert_ne!(first, second);
        assert_eq!(first.len(), 64);
        assert_eq!(token_hash(&first).len(), 32);
        assert_eq!(new_csrf().unwrap().len(), 32);
    }
}
