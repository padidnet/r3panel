//! Hostname policy for tenant domains.
//!
//! Hostnames become nginx `map` keys, so they are restricted to lowercase DNS
//! names (or their punycode form). Wildcards and IP addresses are rejected in
//! v1; an operator can add them later as a deliberate feature.

use std::fmt;

/// Maximum hostname length.
pub const MAX_HOST: usize = 253;
/// Maximum label length.
pub const MAX_LABEL: usize = 63;

/// Domain validation error.
#[derive(Debug, PartialEq, Eq)]
pub enum DomainError {
    /// Empty hostname.
    Empty,
    /// Longer than 253 bytes.
    TooLong,
    /// Fewer than two labels, or an empty label.
    Shape,
    /// A label is invalid.
    Label,
    /// Looks like an IP address.
    Address,
    /// Non-ASCII input; use the punycode form.
    NonAscii,
}

impl fmt::Display for DomainError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => write!(f, "domain is empty"),
            Self::TooLong => write!(f, "domain exceeds {MAX_HOST} bytes"),
            Self::Shape => write!(f, "domain must have at least two non-empty labels"),
            Self::Label => write!(f, "domain label is invalid"),
            Self::Address => write!(f, "IP addresses are not accepted as domains"),
            Self::NonAscii => write!(f, "use the punycode form for international domains"),
        }
    }
}

impl std::error::Error for DomainError {}

/// Validate and normalize a hostname.
///
/// One trailing dot is accepted and removed; ASCII letters are lowercased.
/// Returns the canonical form used as a map key.
pub fn normalize(host: &str) -> Result<String, DomainError> {
    let host = host.strip_suffix('.').unwrap_or(host);
    if host.is_empty() {
        return Err(DomainError::Empty);
    }
    if !host.is_ascii() {
        return Err(DomainError::NonAscii);
    }
    let host = host.to_ascii_lowercase();
    if host.len() > MAX_HOST {
        return Err(DomainError::TooLong);
    }
    let labels: Vec<&str> = host.split('.').collect();
    if labels.len() < 2 || labels.iter().any(|label| label.is_empty()) {
        return Err(DomainError::Shape);
    }
    for label in &labels {
        if label.len() > MAX_LABEL {
            return Err(DomainError::Label);
        }
        if label.starts_with('-') || label.ends_with('-') {
            return Err(DomainError::Label);
        }
        if !label
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        {
            return Err(DomainError::Label);
        }
    }
    if labels
        .iter()
        .all(|label| label.bytes().all(|b| b.is_ascii_digit()))
    {
        return Err(DomainError::Address);
    }
    Ok(host)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_case_and_trailing_dot() {
        assert_eq!(normalize("Example.COM.").unwrap(), "example.com");
    }

    #[test]
    fn accepts_subdomains_and_punycode() {
        for host in [
            "shop.example.com",
            "xn--bcher-kva.example",
            "a-b.example.co",
        ] {
            assert!(normalize(host).is_ok(), "{host}");
        }
    }

    #[test]
    fn rejects_unsafe_and_ambiguous_hosts() {
        for host in [
            "",
            "localhost",
            "-bad.example",
            "bad-.example",
            "a..example",
            "a_b.example",
            "1.2.3.4",
            "*.example.com",
            "exa mple.com",
            "bücher.example",
        ] {
            assert!(normalize(host).is_err(), "{host}");
        }
    }
}
