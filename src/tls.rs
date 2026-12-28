//! Per-domain TLS policy helpers and ACME command construction.
//!
//! The panel stays offline; only the root helper invokes the configured ACME
//! client (`lego`) with a fixed argv derived from a validated hostname.

use std::path::Path;

use crate::config::Config;

/// Accepted per-domain TLS modes.
pub const MODES: &[&str] = &["off", "on", "redirect"];

/// Normalize and validate a per-domain TLS mode.
pub fn normalize_mode(value: &str) -> Option<String> {
    let mode = value.trim().to_ascii_lowercase();
    MODES.contains(&mode.as_str()).then_some(mode)
}

/// Whether a hostname is a leftmost wildcard. HTTP-01 cannot validate it.
pub fn is_wildcard(host: &str) -> bool {
    host.starts_with("*.")
}

/// Build the fixed lego argv for a validated host.
///
/// `--force-cert-domains` makes renewal runs explicit; callers invoke this only
/// when a certificate is missing or nearing expiry.
pub fn lego_args(config: &Config, host: &str, state_dir: &Path) -> Vec<String> {
    vec![
        "run".to_string(),
        "--server".to_string(),
        config.acme_server.clone(),
        "--accept-tos".to_string(),
        "--email".to_string(),
        config.acme_email.trim().to_string(),
        "--domains".to_string(),
        host.to_string(),
        "--http".to_string(),
        "--http.webroot".to_string(),
        config.acme_www_dir.display().to_string(),
        "--path".to_string(),
        state_dir.display().to_string(),
        "--force-cert-domains".to_string(),
    ]
}

/// Parse OpenSSL's `notAfter=Mon DD HH:MM:SS YYYY GMT` line into Unix seconds.
pub fn parse_openssl_enddate(value: &str) -> Option<i64> {
    let text = value.trim();
    let date = text
        .strip_prefix("notAfter=")
        .or_else(|| text.lines().find_map(|line| line.strip_prefix("notAfter=")))?;
    let parts: Vec<&str> = date.split_whitespace().collect();
    if parts.len() != 5 || parts[4] != "GMT" {
        return None;
    }
    let month = match parts[0] {
        "Jan" => 1_i64,
        "Feb" => 2,
        "Mar" => 3,
        "Apr" => 4,
        "May" => 5,
        "Jun" => 6,
        "Jul" => 7,
        "Aug" => 8,
        "Sep" => 9,
        "Oct" => 10,
        "Nov" => 11,
        "Dec" => 12,
        _ => return None,
    };
    let day: i64 = parts[1].parse().ok()?;
    if !(1..=31).contains(&day) {
        return None;
    }
    let clock: Vec<&str> = parts[2].split(':').collect();
    if clock.len() != 3 {
        return None;
    }
    let hour: i64 = clock[0].parse().ok()?;
    let minute: i64 = clock[1].parse().ok()?;
    let second: i64 = clock[2].parse().ok()?;
    let year: i64 = parts[3].parse().ok()?;
    if !(0..=23).contains(&hour)
        || !(0..=59).contains(&minute)
        || !(0..=60).contains(&second)
        || !(1970..=9999).contains(&year)
    {
        return None;
    }
    // Howard Hinnant's civil-from-days inverse: days since 1970-01-01.
    let y = year - i64::from(month <= 2);
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = month + if month > 2 { -3 } else { 9 };
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86_400 + hour * 3_600 + minute * 60 + second)
}

/// Collapse an error to a single bounded line for SQLite/API display.
pub fn short_error(error: &str, max: usize) -> String {
    let flat: String = error
        .chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect();
    let trimmed = flat.trim();
    if trimmed.chars().count() <= max {
        trimmed.to_string()
    } else {
        trimmed.chars().take(max).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_modes_case_insensitively() {
        assert_eq!(normalize_mode(" Off ").unwrap(), "off");
        assert_eq!(normalize_mode("ON").unwrap(), "on");
        assert_eq!(normalize_mode("redirect").unwrap(), "redirect");
        assert!(normalize_mode("force").is_none());
        assert!(normalize_mode("").is_none());
    }

    #[test]
    fn parses_openssl_dates() {
        assert_eq!(
            parse_openssl_enddate("notAfter=Jan  1 00:00:00 1970 GMT"),
            Some(0)
        );
        assert_eq!(
            parse_openssl_enddate("notAfter=Jan  2 01:02:03 1970 GMT"),
            Some(86_400 + 3_600 + 120 + 3)
        );
        assert!(parse_openssl_enddate("notAfter=Bad").is_none());
        assert!(parse_openssl_enddate("notAfter=Dec 28 14:28:44 2026 UTC").is_none());
    }

    #[test]
    fn builds_fixed_lego_arguments() {
        let config = Config {
            acme_email: "admin@example.com".to_string(),
            acme_server: "https://acme.example/directory".to_string(),
            acme_www_dir: "/var/www/acme".into(),
            ..Config::default()
        };
        let args = lego_args(&config, "shop.example.com", Path::new("/var/lib/acme/x"));
        assert_eq!(args[0], "run");
        assert!(args.contains(&"--domains".to_string()));
        assert!(args.contains(&"shop.example.com".to_string()));
        assert!(args.contains(&"--http.webroot".to_string()));
        assert!(args.contains(&"/var/www/acme".to_string()));
        assert!(args.contains(&"--force-cert-domains".to_string()));
        assert_eq!(short_error("bad\nthing", 4), "bad ");
    }
}
