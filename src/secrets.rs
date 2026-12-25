//! At-rest secret storage for database password accounts.
//!
//! Secrets are encrypted with ChaCha20-Poly1305 using a random 256-bit key in
//! `<state_dir>/secrets.key` (mode `0600`). SQLite stores only the nonce,
//! ciphertext, version and timestamps, so copies of `state.db` do not expose
//! plaintext database passwords. The database name is authenticated as
//! associated data so a ciphertext cannot be moved between database rows.

use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};

use crate::modes::{normalize_file, DATABASE_MODE};
use crate::token;

/// Name of the state key file.
pub const KEY_FILE: &str = "secrets.key";

/// Secret storage failure. Messages never contain secret material.
#[derive(Debug)]
pub enum SecretError {
    /// Filesystem or random source error.
    Io(std::io::Error),
    /// The key file is missing or malformed.
    Key,
    /// The key file has unsafe permissions.
    InsecureKey,
    /// Ciphertext authentication failed or input is malformed.
    Decrypt,
}

impl fmt::Display for SecretError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "secrets: {error}"),
            Self::Key => write!(f, "secrets: key file is missing or malformed"),
            Self::InsecureKey => write!(f, "secrets: key file must be mode 0600"),
            Self::Decrypt => write!(f, "secrets: ciphertext could not be decrypted"),
        }
    }
}

impl std::error::Error for SecretError {}

impl From<std::io::Error> for SecretError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

/// Sealed secret as stored in SQLite.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SealedSecret {
    /// Hex-encoded 12-byte nonce.
    pub nonce: String,
    /// Hex-encoded ciphertext including authentication tag.
    pub ciphertext: String,
}

/// The secret key used to seal and open database passwords.
pub struct SecretKey {
    cipher: ChaCha20Poly1305,
}

impl SecretKey {
    /// Path of the key file inside `state_dir`.
    pub fn path(state_dir: &Path) -> PathBuf {
        state_dir.join(KEY_FILE)
    }

    /// Load the key, failing if it does not exist or is malformed.
    pub fn load(state_dir: &Path) -> Result<Self, SecretError> {
        let path = Self::path(state_dir);
        let metadata = fs::symlink_metadata(&path).map_err(|_| SecretError::Key)?;
        if !metadata.is_file() {
            return Err(SecretError::Key);
        }
        if metadata.permissions().mode() & 0o077 != 0 {
            return Err(SecretError::InsecureKey);
        }
        let text = fs::read_to_string(&path).map_err(|_| SecretError::Key)?;
        let bytes = decode_hex(text.trim()).ok_or(SecretError::Key)?;
        let key: [u8; 32] = bytes.try_into().map_err(|_| SecretError::Key)?;
        Ok(Self {
            cipher: ChaCha20Poly1305::new(&Key::from(key)),
        })
    }

    /// Create or load the key, normalizing a new or existing file to mode 0600.
    pub fn load_or_create(state_dir: &Path) -> Result<Self, SecretError> {
        let path = Self::path(state_dir);
        if path.exists() {
            normalize_file(&path, DATABASE_MODE).map_err(|_| SecretError::InsecureKey)?;
            return Self::load(state_dir);
        }
        let key_bytes = token::random_bytes(32)?;
        let key: [u8; 32] = key_bytes.try_into().map_err(|_| SecretError::Key)?;
        let text = format!("{}\n", encode_hex(&key));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(DATABASE_MODE)
            .open(&path)
        {
            Ok(mut file) => {
                file.write_all(text.as_bytes())?;
                file.sync_all()?;
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error.into()),
        }
        normalize_file(&path, DATABASE_MODE).map_err(|_| SecretError::InsecureKey)?;
        Self::load(state_dir)
    }

    /// Ensure the key exists and has mode 0600. Used by `init`.
    pub fn ensure(state_dir: &Path) -> Result<(), SecretError> {
        let _ = Self::load_or_create(state_dir)?;
        Ok(())
    }

    /// Encrypt `plaintext` bound to `database_name` as associated data.
    pub fn seal(&self, database_name: &str, plaintext: &str) -> Result<SealedSecret, SecretError> {
        let nonce_bytes = token::random_bytes(12)?;
        let nonce: [u8; 12] = nonce_bytes.try_into().map_err(|_| SecretError::Decrypt)?;
        let aad = associated_data(database_name);
        let ciphertext = self
            .cipher
            .encrypt(
                &Nonce::from(nonce),
                Payload {
                    msg: plaintext.as_bytes(),
                    aad: aad.as_bytes(),
                },
            )
            .map_err(|_| SecretError::Decrypt)?;
        Ok(SealedSecret {
            nonce: encode_hex(&nonce),
            ciphertext: encode_hex(&ciphertext),
        })
    }

    /// Decrypt a sealed secret bound to `database_name`.
    pub fn open(&self, database_name: &str, sealed: &SealedSecret) -> Result<String, SecretError> {
        let nonce_bytes = decode_hex(&sealed.nonce).ok_or(SecretError::Decrypt)?;
        let nonce: [u8; 12] = nonce_bytes.try_into().map_err(|_| SecretError::Decrypt)?;
        let ciphertext = decode_hex(&sealed.ciphertext).ok_or(SecretError::Decrypt)?;
        let aad = associated_data(database_name);
        let plaintext = self
            .cipher
            .decrypt(
                &Nonce::from(nonce),
                Payload {
                    msg: &ciphertext,
                    aad: aad.as_bytes(),
                },
            )
            .map_err(|_| SecretError::Decrypt)?;
        String::from_utf8(plaintext).map_err(|_| SecretError::Decrypt)
    }
}

fn associated_data(database_name: &str) -> String {
    format!("r3panel-database:{database_name}")
}

fn encode_hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

fn decode_hex(text: &str) -> Option<Vec<u8>> {
    if text.len() % 2 != 0 || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let mut out = Vec::with_capacity(text.len() / 2);
    let bytes = text.as_bytes();
    for pair in bytes.chunks_exact(2) {
        let high = hex_value(pair[0])?;
        let low = hex_value(pair[1])?;
        out.push((high << 4) | low);
    }
    Some(out)
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Read the key file with a raw file handle for tests and diagnostics.
pub fn key_file_is_secure(state_dir: &Path) -> bool {
    let path = SecretKey::path(state_dir);
    let Ok(metadata) = fs::symlink_metadata(&path) else {
        return false;
    };
    metadata.is_file() && metadata.permissions().mode() & 0o077 == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("r3panel-secrets-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn seal_and_open_round_trip_and_bind_database_name() {
        let dir = temp_dir("roundtrip");
        let key = SecretKey::load_or_create(&dir).unwrap();
        let sealed = key.seal("shop_db", "0123456789abcdef").unwrap();
        assert!(!sealed.ciphertext.contains("0123456789abcdef"));
        assert_eq!(key.open("shop_db", &sealed).unwrap(), "0123456789abcdef");
        assert!(key.open("other_db", &sealed).is_err());
        let mut tampered = sealed.clone();
        tampered.ciphertext.push('0');
        assert!(key.open("shop_db", &tampered).is_err());
    }

    #[test]
    fn key_file_is_private_and_reloaded() {
        let dir = temp_dir("keyfile");
        let first = SecretKey::load_or_create(&dir).unwrap();
        let metadata = fs::metadata(SecretKey::path(&dir)).unwrap();
        assert_eq!(metadata.permissions().mode() & 0o777, 0o600);
        let second = SecretKey::load(&dir).unwrap();
        let sealed = first.seal("shop_db", "secret").unwrap();
        assert_eq!(second.open("shop_db", &sealed).unwrap(), "secret");
        fs::set_permissions(SecretKey::path(&dir), fs::Permissions::from_mode(0o644)).unwrap();
        assert!(matches!(
            SecretKey::load(&dir),
            Err(SecretError::InsecureKey)
        ));
        SecretKey::load_or_create(&dir).unwrap();
        assert!(key_file_is_secure(&dir));
    }

    #[test]
    fn missing_key_does_not_create_on_load() {
        let dir = temp_dir("missing");
        assert!(SecretKey::load(&dir).is_err());
        assert!(!SecretKey::path(&dir).exists());
    }
}
