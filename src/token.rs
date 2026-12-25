//! Random tokens for domain verification.
//!
//! Tokens are public (published in DNS), so they are not secrets; they only
//! need to be unpredictable. `/dev/urandom` is read directly, with no extra
//! dependency and no `unsafe`.

use std::fmt::Write as _;
use std::fs::File;
use std::io::{self, Read};

/// Return `bytes` cryptographically random bytes.
pub fn random_bytes(bytes: usize) -> io::Result<Vec<u8>> {
    let mut buffer = vec![0u8; bytes];
    File::open("/dev/urandom")?.read_exact(&mut buffer)?;
    Ok(buffer)
}

/// Return `bytes` cryptographically random bytes as lowercase hex.
pub fn random_hex(bytes: usize) -> io::Result<String> {
    let buffer = random_bytes(bytes)?;
    let mut out = String::with_capacity(bytes * 2);
    for byte in buffer {
        let _ = write!(out, "{byte:02x}");
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_lowercase_hex_of_the_right_length() {
        let token = random_hex(32).unwrap();
        assert_eq!(token.len(), 64);
        assert!(token.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_eq!(token, token.to_ascii_lowercase());
    }

    #[test]
    fn two_tokens_differ() {
        assert_ne!(random_hex(32).unwrap(), random_hex(32).unwrap());
    }
}
