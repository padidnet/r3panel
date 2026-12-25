//! Scoped API tokens for third-party automation.
//!
//! Tokens are independent from panel passwords and session cookies. Only a
//! SHA-256 hash is stored; the plaintext `r3t_...` secret is returned once at
//! creation. Scopes are explicit capability labels and are checked alongside
//! the owning account's normal root/self authorization.

use std::fmt;

use crate::{auth, token};

/// Token prefix used to recognize API tokens in Basic auth passwords.
pub const PREFIX: &str = "r3t_";
/// Maximum token name length in bytes.
pub const MAX_NAME: usize = 50;
/// Maximum active (stored) tokens per user.
pub const MAX_TOKENS_PER_USER: usize = 50;

/// One capability delegated to an API token.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Scope {
    /// Read/list/download through Dufs/WebDAV.
    FilesRead,
    /// Upload/modify/delete through Dufs/WebDAV.
    FilesWrite,
    /// Read self-scoped account resources through the JSON API.
    AccountRead,
    /// Mutate self-scoped account resources through the JSON API.
    AccountWrite,
    /// Read root-only management/system endpoints.
    AdminRead,
    /// Mutate root-only management endpoints.
    AdminWrite,
}

impl Scope {
    /// Every supported scope in stable display order.
    pub const ALL: [Self; 6] = [
        Self::FilesRead,
        Self::FilesWrite,
        Self::AccountRead,
        Self::AccountWrite,
        Self::AdminRead,
        Self::AdminWrite,
    ];

    /// Canonical lowercase scope name.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::FilesRead => "files:read",
            Self::FilesWrite => "files:write",
            Self::AccountRead => "account:read",
            Self::AccountWrite => "account:write",
            Self::AdminRead => "admin:read",
            Self::AdminWrite => "admin:write",
        }
    }

    /// Parse one canonical scope name.
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim() {
            "files:read" => Some(Self::FilesRead),
            "files:write" => Some(Self::FilesWrite),
            "account:read" => Some(Self::AccountRead),
            "account:write" => Some(Self::AccountWrite),
            "admin:read" => Some(Self::AdminRead),
            "admin:write" => Some(Self::AdminWrite),
            _ => None,
        }
    }
}

impl fmt::Display for Scope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// API token validation error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenError {
    /// Token name is empty, too long or contains disallowed characters.
    Name,
    /// No scopes were selected.
    EmptyScopes,
    /// A scope name is not supported.
    UnknownScope(String),
    /// Expiry is not in the future.
    Expiry,
    /// The user already has the maximum number of tokens.
    Limit,
}

impl fmt::Display for TokenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Name => write!(
                f,
                "token name must be 1-{MAX_NAME} ASCII letters, digits, `_` or `-`"
            ),
            Self::EmptyScopes => write!(f, "at least one token scope is required"),
            Self::UnknownScope(scope) => write!(f, "unknown API token scope `{scope}`"),
            Self::Expiry => write!(f, "token expiry must be in the future"),
            Self::Limit => write!(f, "user already has {MAX_TOKENS_PER_USER} API tokens"),
        }
    }
}

impl std::error::Error for TokenError {}

/// Validate and canonicalize a token name.
pub fn validate_name(value: &str) -> Result<String, TokenError> {
    let name = value.trim();
    if !(1..=MAX_NAME).contains(&name.len())
        || !name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
    {
        return Err(TokenError::Name);
    }
    Ok(name.to_string())
}

/// Validate, deduplicate and sort requested scopes.
pub fn normalize_scopes(values: &[String]) -> Result<Vec<String>, TokenError> {
    let mut scopes = Vec::new();
    for raw in values {
        let scope = Scope::parse(raw).ok_or_else(|| TokenError::UnknownScope(raw.clone()))?;
        let name = scope.as_str().to_string();
        if !scopes.contains(&name) {
            scopes.push(name);
        }
    }
    if scopes.is_empty() {
        return Err(TokenError::EmptyScopes);
    }
    scopes.sort();
    Ok(scopes)
}

/// Serialize canonical scopes for SQLite (`a,b,c`).
pub fn scopes_to_string(scopes: &[String]) -> String {
    scopes.join(",")
}

/// Parse stored scopes back into a sorted, deduplicated list.
pub fn parse_scopes(text: &str) -> Vec<String> {
    let mut scopes: Vec<String> = text
        .split(',')
        .map(str::trim)
        .filter(|scope| !scope.is_empty())
        .map(str::to_string)
        .collect();
    scopes.sort();
    scopes.dedup();
    scopes
}

/// Whether a token's scopes include the required capability.
pub fn allows(scopes: &[String], scope: Scope) -> bool {
    scopes.iter().any(|value| value == scope.as_str())
}

/// Generate a new 256-bit token secret (`r3t_` + 64 lowercase hex).
pub fn new_token() -> Result<String, String> {
    token::random_hex(32)
        .map(|secret| format!("{PREFIX}{secret}"))
        .map_err(|error| format!("random token: {error}"))
}

/// Whether a value has the exact API-token shape.
pub fn looks_like_token(value: &str) -> bool {
    value.len() == PREFIX.len() + 64
        && value.starts_with(PREFIX)
        && value[PREFIX.len()..]
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit())
}

/// Hash a token secret for storage and lookup.
pub fn hash(token: &str) -> Vec<u8> {
    auth::token_hash(token)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scopes_are_validated_deduplicated_and_sorted() {
        let scopes = normalize_scopes(&[
            "files:write".to_string(),
            " account:read ".to_string(),
            "files:write".to_string(),
        ])
        .unwrap();
        assert_eq!(scopes, vec!["account:read", "files:write"]);
        assert!(allows(&scopes, Scope::FilesWrite));
        assert!(!allows(&scopes, Scope::FilesRead));
        assert_eq!(normalize_scopes(&[]), Err(TokenError::EmptyScopes));
        assert_eq!(
            normalize_scopes(&["root".to_string()]),
            Err(TokenError::UnknownScope("root".to_string()))
        );
        assert_eq!(
            parse_scopes("files:read,files:write"),
            vec!["files:read", "files:write"]
        );
    }

    #[test]
    fn names_and_token_shapes_are_bounded() {
        assert_eq!(validate_name(" ci-deploy_1 ").unwrap(), "ci-deploy_1");
        for bad in ["", "bad name", "bad/name", &"a".repeat(MAX_NAME + 1)] {
            assert_eq!(validate_name(bad), Err(TokenError::Name), "{bad}");
        }
        let first = new_token().unwrap();
        let second = new_token().unwrap();
        assert_ne!(first, second);
        assert!(looks_like_token(&first));
        assert_eq!(first.len(), PREFIX.len() + 64);
        assert_eq!(hash(&first).len(), 32);
        assert!(!looks_like_token("r3t_short"));
        assert!(!looks_like_token(&"x".repeat(68)));
    }
}
