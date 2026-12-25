//! Tenant SSH public-key validation and fingerprinting.
//!
//! Only plain OpenSSH public-key lines are accepted. Authorized-key options
//! and multi-line input are rejected so a panel-managed key can never become
//! a configuration injection into `authorized_keys`.

use std::fmt;

use sha2::{Digest, Sha256};

/// Maximum accepted public-key line, in bytes.
pub const MAX_KEY_LINE: usize = 4096;
/// Maximum accepted key name, in bytes.
pub const MAX_NAME: usize = 64;

const KEY_TYPES: &[&str] = &[
    "ssh-ed25519",
    "ssh-rsa",
    "ecdsa-sha2-nistp256",
    "ecdsa-sha2-nistp384",
    "ecdsa-sha2-nistp521",
    "sk-ssh-ed25519@openssh.com",
    "sk-ecdsa-sha2-nistp256@openssh.com",
];

/// A validated public key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedKey {
    /// Canonical one-line key without options.
    pub canonical: String,
    /// `SHA256:<unpadded-base64>` fingerprint of the key blob.
    pub fingerprint: String,
}

/// Key validation error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyError {
    /// The key or name is empty.
    Empty,
    /// The key line or name is too long.
    TooLong,
    /// The input contains a control character or newline.
    Control,
    /// The key type is not accepted.
    UnsupportedType,
    /// The key data is not a valid SSH public key.
    Malformed,
    /// The key name does not match the allowed grammar.
    InvalidName,
}

impl fmt::Display for KeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => write!(f, "value must not be empty"),
            Self::TooLong => write!(f, "value is too long"),
            Self::Control => write!(f, "value contains a control character"),
            Self::UnsupportedType => write!(f, "unsupported SSH key type"),
            Self::Malformed => write!(f, "malformed SSH public key"),
            Self::InvalidName => write!(
                f,
                "key name must be 1-{MAX_NAME} characters of a-z, 0-9, `.`, `_` or `-`, starting with a letter or digit"
            ),
        }
    }
}

impl std::error::Error for KeyError {}

/// Normalize and validate a key label.
pub fn validate_name(value: &str) -> Result<String, KeyError> {
    let name = value.trim().to_ascii_lowercase();
    if name.is_empty() {
        return Err(KeyError::Empty);
    }
    if name.len() > MAX_NAME {
        return Err(KeyError::TooLong);
    }
    let valid = name.bytes().all(|byte| {
        byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'.' | b'_' | b'-')
    }) && name
        .as_bytes()
        .first()
        .is_some_and(u8::is_ascii_alphanumeric);
    if valid {
        Ok(name)
    } else {
        Err(KeyError::InvalidName)
    }
}

/// Validate and canonicalize one OpenSSH public-key line.
pub fn parse_public_key(input: &str) -> Result<ParsedKey, KeyError> {
    if input.is_empty() {
        return Err(KeyError::Empty);
    }
    if input.len() > MAX_KEY_LINE {
        return Err(KeyError::TooLong);
    }
    if input.bytes().any(|byte| byte < 0x20 || byte == 0x7f) {
        return Err(KeyError::Control);
    }
    let line = input.trim_matches(' ');
    if line.is_empty() {
        return Err(KeyError::Empty);
    }
    let mut fields = line.split(' ').filter(|field| !field.is_empty());
    let key_type = fields.next().ok_or(KeyError::Empty)?;
    if !KEY_TYPES.contains(&key_type) {
        return Err(KeyError::UnsupportedType);
    }
    let encoded = fields.next().ok_or(KeyError::Malformed)?;
    if encoded.len() > 4096 {
        return Err(KeyError::TooLong);
    }
    let blob = crate::base64::decode(encoded).ok_or(KeyError::Malformed)?;
    if blob.len() < 8 || blob.len() > 8192 {
        return Err(KeyError::Malformed);
    }
    let (declared, rest) = take_string(&blob).ok_or(KeyError::Malformed)?;
    if declared != key_type.as_bytes() || rest.is_empty() {
        return Err(KeyError::Malformed);
    }
    let comment = fields.collect::<Vec<_>>().join(" ");
    let canonical = if comment.is_empty() {
        format!("{key_type} {encoded}")
    } else {
        format!("{key_type} {encoded} {comment}")
    };
    if canonical.len() > MAX_KEY_LINE {
        return Err(KeyError::TooLong);
    }
    let digest = Sha256::digest(&blob);
    let fingerprint = format!("SHA256:{}", crate::base64::encode_unpadded(&digest));
    Ok(ParsedKey {
        canonical,
        fingerprint,
    })
}

fn take_string(blob: &[u8]) -> Option<(&[u8], &[u8])> {
    let bytes: [u8; 4] = blob.get(..4)?.try_into().ok()?;
    let length = usize::try_from(u32::from_be_bytes(bytes)).ok()?;
    let end = 4usize.checked_add(length)?;
    let value = blob.get(4..end)?;
    Some((value, &blob[end..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key_line(key_type: &str, payload: &[u8]) -> String {
        let mut blob = Vec::new();
        blob.extend_from_slice(&(key_type.len() as u32).to_be_bytes());
        blob.extend_from_slice(key_type.as_bytes());
        blob.extend_from_slice(payload);
        let mut encoded = crate::base64::encode_unpadded(&blob);
        while encoded.len() % 4 != 0 {
            encoded.push('=');
        }
        format!("{key_type} {encoded}")
    }

    #[test]
    fn accepts_plain_public_keys_and_normalizes_comments() {
        let line = format!("  {}  laptop  work  ", key_line("ssh-ed25519", b"payload"));
        let parsed = parse_public_key(&line).unwrap();
        assert!(parsed.canonical.starts_with("ssh-ed25519 "));
        assert!(parsed.canonical.ends_with(" laptop work"));
        assert!(parsed.fingerprint.starts_with("SHA256:"));
        assert_eq!(parsed.fingerprint.len(), 50);
        assert_eq!(parse_public_key(&parsed.canonical).unwrap(), parsed);
    }

    #[test]
    fn rejects_options_controls_bad_base64_and_unknown_types() {
        let valid = key_line("ssh-ed25519", b"payload");
        let data = valid.split(' ').nth(1).unwrap();
        assert_eq!(
            parse_public_key(&format!("command=\"/bin/sh\" {valid}")),
            Err(KeyError::UnsupportedType)
        );
        assert_eq!(
            parse_public_key(&format!("{valid}\n")),
            Err(KeyError::Control)
        );
        assert_eq!(
            parse_public_key(&format!("ssh-ed25519 {data}\n")),
            Err(KeyError::Control)
        );
        assert_eq!(
            parse_public_key("ssh-dss AAAAB3NzaC1kc3MAAACB"),
            Err(KeyError::UnsupportedType)
        );
        assert_eq!(
            parse_public_key("ssh-ed25519 !!!!"),
            Err(KeyError::Malformed)
        );
        assert_eq!(
            parse_public_key("ssh-ed25519 AAAAC3NzaC1yc2E="),
            Err(KeyError::Malformed)
        );
        assert_eq!(
            parse_public_key(&"x".repeat(MAX_KEY_LINE + 1)),
            Err(KeyError::TooLong)
        );
    }

    #[test]
    fn key_names_are_lowercase_and_bounded() {
        assert_eq!(validate_name(" Laptop-1 ").unwrap(), "laptop-1");
        for bad in ["", "-laptop", "laptop/1", "laptop name", &"a".repeat(65)] {
            assert!(validate_name(bad).is_err(), "{bad}");
        }
    }
}
