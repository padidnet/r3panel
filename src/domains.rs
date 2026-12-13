//! Hostname policy for tenant domains.
//!
//! Hostnames become nginx `map` keys, so they are normalized to lowercase
//! ASCII (A-labels) before storage. Input may be Unicode; it is converted with
//! the `idna` crate. Wildcards are allowed only as the leftmost label
//! (`*.example.com`) and must cover at least two labels after the `*`, so
//! `*.com` is refused.

use std::fmt;

/// Maximum hostname length, in bytes.
pub const MAX_HOST: usize = 253;
/// Maximum label length, in bytes.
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
    /// The internationalized form could not be converted.
    Idn,
    /// A wildcard is misplaced, repeated, or too broad.
    Wildcard,
}

impl fmt::Display for DomainError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => write!(f, "domain is empty"),
            Self::TooLong => write!(f, "domain exceeds {MAX_HOST} bytes"),
            Self::Shape => write!(f, "domain must have at least two non-empty labels"),
            Self::Label => write!(f, "domain label is invalid"),
            Self::Address => write!(f, "IP addresses are not accepted as domains"),
            Self::Idn => write!(f, "domain is not a valid internationalized name"),
            Self::Wildcard => write!(
                f,
                "wildcards are allowed only as the leftmost label and must cover a domain, \
                 for example *.example.com"
            ),
        }
    }
}

impl std::error::Error for DomainError {}

/// Validate and normalize a hostname.
///
/// Accepts one trailing dot, Unicode input and a leftmost `*.` wildcard.
/// Returns the canonical A-label form used as a map key.
pub fn normalize(host: &str) -> Result<String, DomainError> {
    let host = host.strip_suffix('.').unwrap_or(host);
    if host.is_empty() {
        return Err(DomainError::Empty);
    }
    let (wildcard, base) = match host.strip_prefix("*.") {
        Some(base) => (true, base),
        None => (false, host),
    };
    if base.is_empty() {
        return Err(DomainError::Empty);
    }
    if base.contains('*') {
        return Err(DomainError::Wildcard);
    }

    let ascii = idna::domain_to_ascii(base).map_err(|_| DomainError::Idn)?;
    if ascii.is_empty() {
        return Err(DomainError::Empty);
    }
    if ascii.len() > MAX_HOST {
        return Err(DomainError::TooLong);
    }

    let labels: Vec<&str> = ascii.split('.').collect();
    // A wildcard still needs a registrable base: `*.com` is refused because the
    // base has only one label.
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
    if !wildcard
        && labels
            .iter()
            .all(|label| label.bytes().all(|b| b.is_ascii_digit()))
    {
        return Err(DomainError::Address);
    }

    let normalized = if wildcard {
        format!("*.{ascii}")
    } else {
        ascii
    };
    if normalized.len() > MAX_HOST {
        return Err(DomainError::TooLong);
    }
    Ok(normalized)
}

/// DNS name that must hold the verification TXT record.
///
/// A wildcard is authorized by proving control of its base domain, because
/// whoever controls the zone controls every name under it.
pub fn verification_name(host: &str) -> String {
    let base = host.strip_prefix("*.").unwrap_or(host);
    format!("_r3panel.{base}")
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
    fn converts_unicode_to_a_labels() {
        assert_eq!(
            normalize("bücher.example").unwrap(),
            "xn--bcher-kva.example"
        );
        assert_eq!(
            normalize("BÜCHER.Example.").unwrap(),
            "xn--bcher-kva.example"
        );
        assert_eq!(
            normalize("*.bücher.example").unwrap(),
            "*.xn--bcher-kva.example"
        );
    }

    #[test]
    fn accepts_leftmost_wildcards() {
        assert_eq!(normalize("*.Example.COM.").unwrap(), "*.example.com");
        assert_eq!(normalize("*.sub.example.com").unwrap(), "*.sub.example.com");
    }

    #[test]
    fn rejects_broad_or_misplaced_wildcards() {
        for host in [
            "*.com",
            "*.*.example.com",
            "foo.*.example.com",
            "*example.com",
            "**.example.com",
            "*.",
        ] {
            assert!(normalize(host).is_err(), "{host}");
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
            "exa mple.com",
            "exa!mple.com",
        ] {
            assert!(normalize(host).is_err(), "{host}");
        }
    }

    #[test]
    fn verification_names_use_the_base_of_a_wildcard() {
        assert_eq!(verification_name("example.com"), "_r3panel.example.com");
        assert_eq!(verification_name("*.example.com"), "_r3panel.example.com");
        assert_eq!(
            verification_name("*.sub.example.com"),
            "_r3panel.sub.example.com"
        );
        assert_eq!(
            verification_name("xn--bcher-kva.example"),
            "_r3panel.xn--bcher-kva.example"
        );
    }

    #[test]
    fn normalization_is_idempotent() {
        for host in ["example.com", "*.example.com", "bücher.example"] {
            let once = normalize(host).unwrap();
            assert_eq!(normalize(&once).unwrap(), once);
        }
    }
}
