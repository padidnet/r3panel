//! Hostname and web-path policy for user domains.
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
/// Default web root relative to a user's home.
pub const DEFAULT_WEB_PATH: &str = "public_html";
/// Maximum relative web path length, in bytes.
pub const MAX_WEB_PATH: usize = 512;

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
    /// Web path is not a safe relative path under the user's home.
    WebPath,
    /// TLS mode must be `off`, `on` or `redirect`.
    TlsMode,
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
            Self::WebPath => write!(
                f,
                "web_path must be a relative path under the user home using letters, digits, `.`, `_`, `-` and `/` without `.` or `..` components"
            ),
            Self::TlsMode => write!(f, "tls_mode must be off, on or redirect"),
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

/// Validate a domain web root relative to the user's home directory.
pub fn normalize_web_path(input: &str) -> Result<String, DomainError> {
    let path = input.trim();
    if path.is_empty() || path.len() > MAX_WEB_PATH {
        return Err(DomainError::WebPath);
    }
    if path.starts_with('/') || path.ends_with('/') || path.contains("//") {
        return Err(DomainError::WebPath);
    }
    for component in path.split('/') {
        if component.is_empty()
            || component == "."
            || component == ".."
            || !component
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
        {
            return Err(DomainError::WebPath);
        }
    }
    Ok(path.to_string())
}

/// Validate and normalize a per-domain TLS mode (`off`, `on`, `redirect`).
pub fn normalize_tls_mode(input: &str) -> Result<String, DomainError> {
    crate::tls::normalize_mode(input).ok_or(DomainError::TlsMode)
}

/// Maximum domain sub-path route prefix length.
pub const MAX_ROUTE_PREFIX: usize = 255;

/// Validate and normalize an optional domain sub-path route prefix.
pub fn normalize_route_prefix(input: &str) -> Result<String, DomainError> {
    let prefix = input.trim();
    if prefix.len() < 2
        || prefix.len() > MAX_ROUTE_PREFIX
        || !prefix.starts_with('/')
        || !prefix.ends_with('/')
        || prefix.contains("//")
    {
        return Err(DomainError::WebPath);
    }
    for component in prefix
        .trim_start_matches('/')
        .trim_end_matches('/')
        .split('/')
    {
        if component.is_empty()
            || component == "."
            || component == ".."
            || !component.bytes().all(|byte| {
                byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-' | b'~')
            })
        {
            return Err(DomainError::WebPath);
        }
    }
    Ok(prefix.to_string())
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

    #[test]
    fn tls_modes_are_strict() {
        assert_eq!(normalize_tls_mode(" ON ").unwrap(), "on");
        assert_eq!(normalize_tls_mode("redirect").unwrap(), "redirect");
        assert_eq!(normalize_tls_mode("off").unwrap(), "off");
        assert!(normalize_tls_mode("strict").is_err());
    }

    #[test]
    fn web_paths_are_safe_relative_paths() {
        assert_eq!(normalize_web_path("public_html").unwrap(), "public_html");
        assert_eq!(
            normalize_web_path("sites/blog/public").unwrap(),
            "sites/blog/public"
        );
        for bad in [
            "",
            "/etc",
            "../public",
            "public/../x",
            "a//b",
            "a/",
            "web root",
            "a;b",
            "a\nb",
            &"a".repeat(MAX_WEB_PATH + 1),
        ] {
            assert!(normalize_web_path(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn route_prefixes_are_safe_mount_points() {
        assert_eq!(normalize_route_prefix("/api/").unwrap(), "/api/");
        assert_eq!(
            normalize_route_prefix("/v1/bot_ws/").unwrap(),
            "/v1/bot_ws/"
        );
        for bad in [
            "",
            "/",
            "api/",
            "/api",
            "/a//b/",
            "/../x/",
            "/a b/",
            "/a?b/",
            &"/a".repeat(200),
        ] {
            assert!(normalize_route_prefix(bad).is_err(), "{bad:?}");
        }
    }
}
