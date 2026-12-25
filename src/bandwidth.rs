//! Monthly transfer accounting from nginx access-log records.
//!
//! Packages store `bandwidth_mb` as a monthly MiB allowance (`0` unlimited).
//! This module owns the pure rules: UTC calendar-month periods, parsing the
//! JSON access-log format, attributing hosted domains and `/files/<user>/`
//! WebDAV traffic to users, and policy names. The privileged helper owns log
//! I/O, SQLite updates and the nginx over-limit marker.

use std::collections::HashMap;

use serde_json::Value;

/// Bytes in one MiB.
pub const MIB: u64 = 1024 * 1024;

/// Over-limit behaviour selected by `bandwidth_policy`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Policy {
    /// Do not track new log lines; clear any stale over-limit markers/flags.
    None,
    /// Track usage and audit warnings at the configured threshold only.
    Notify,
    /// Track usage, warn, and gate hosted HTTP/HTTPS when the limit is reached.
    HttpLimit,
}

impl Policy {
    /// Parse a configured policy word.
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "none" => Some(Self::None),
            "notify" => Some(Self::Notify),
            "http_limit" => Some(Self::HttpLimit),
            _ => None,
        }
    }

    /// Canonical configuration word.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Notify => "notify",
            Self::HttpLimit => "http_limit",
        }
    }
}

/// One parsed nginx bandwidth log record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogEntry {
    /// Request completion timestamp in Unix seconds.
    pub timestamp: i64,
    /// Request host.
    pub host: String,
    /// Request URI including any query string.
    pub uri: String,
    /// Bytes sent to the client.
    pub bytes: u64,
}

/// UTC calendar month (`YYYY-MM`) containing a Unix timestamp.
pub fn period_for_timestamp(timestamp: i64) -> String {
    let days = timestamp.div_euclid(86_400);
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = mp + if mp < 10 { 3 } else { -9 };
    let year = if month <= 2 { year + 1 } else { year };
    format!("{year:04}-{month:02}")
}

/// Current UTC calendar month for a timestamp.
pub fn current_period(now: i64) -> String {
    period_for_timestamp(now)
}

/// Convert a package MiB allowance to bytes (`0` stays unlimited).
pub fn limit_bytes(limit_mb: u64) -> u64 {
    limit_mb.saturating_mul(MIB)
}

/// Parse one JSON line written by the `r3panel_bandwidth` nginx log format.
///
/// Expected shape:
/// `{"ts":1765800000.123,"host":"shop.example.com","uri":"/","status":200,"bytes":1234}`.
pub fn parse_log_line(line: &str) -> Option<LogEntry> {
    let mut value: Value = serde_json::from_str(line.trim()).ok()?;
    let object = value.as_object_mut()?;
    let ts = object.remove("ts")?.as_f64()?;
    if !ts.is_finite() || ts < 0.0 {
        return None;
    }
    let host = object.remove("host")?.as_str()?.trim().to_ascii_lowercase();
    let uri = object.remove("uri")?.as_str()?.to_string();
    let bytes = object.remove("bytes")?.as_u64()?;
    if bytes > i64::MAX as u64 {
        return None;
    }
    Some(LogEntry {
        timestamp: ts.floor() as i64,
        host: host.trim_end_matches('.').to_string(),
        uri,
        bytes,
    })
}

/// Find the owning user for a hostname, including leftmost wildcard bindings.
pub fn domain_owner(host: &str, owners: &HashMap<String, i64>) -> Option<i64> {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if let Some(user_id) = owners.get(&host) {
        return Some(*user_id);
    }
    let mut best: Option<(&str, i64)> = None;
    for (pattern, user_id) in owners {
        let Some(suffix) = pattern.strip_prefix('*') else {
            continue;
        };
        if !suffix.starts_with('.') || !host.ends_with(suffix) || host.len() <= suffix.len() {
            continue;
        }
        if best.is_none_or(|(current, _)| pattern.len() > current.len()) {
            best = Some((pattern.as_str(), *user_id));
        }
    }
    best.map(|(_, user_id)| user_id)
}

/// Attribute a log entry to a user: verified-host traffic by host, and
/// WebDAV/file-manager traffic by the `/files/<username>/` route.
pub fn attribute_user(
    entry: &LogEntry,
    domain_owners: &HashMap<String, i64>,
    username_ids: &HashMap<String, i64>,
) -> Option<i64> {
    if let Some(user_id) = domain_owner(&entry.host, domain_owners) {
        return Some(user_id);
    }
    let path = entry.uri.split('?').next().unwrap_or("");
    let mut segments = path.split('/');
    if !segments.next()?.is_empty() || segments.next()? != "files" {
        return None;
    }
    let username = segments.next()?;
    if username.is_empty() {
        return None;
    }
    username_ids.get(username).copied()
}

/// Parse and attribute one log line, returning `(user_id, period, bytes)`.
pub fn account_line(
    line: &str,
    domain_owners: &HashMap<String, i64>,
    username_ids: &HashMap<String, i64>,
) -> Option<(i64, String, u64)> {
    let entry = parse_log_line(line)?;
    if entry.bytes == 0 {
        return None;
    }
    let user_id = attribute_user(&entry, domain_owners, username_ids)?;
    Some((user_id, period_for_timestamp(entry.timestamp), entry.bytes))
}

/// Oldest UTC month retained by `bandwidth_retention_months`.
///
/// `0` disables pruning (returns `None`); otherwise the current month and
/// the previous `months - 1` months are kept.
pub fn retention_cutoff_period(now: i64, months: u32) -> Option<String> {
    if months == 0 {
        return None;
    }
    let current = current_period(now);
    let (year, month) = current.split_once('-')?;
    let year: i64 = year.parse().ok()?;
    let month: i64 = month.parse().ok()?;
    let total = year * 12 + (month - 1) - i64::from(months - 1);
    let cutoff_year = total.div_euclid(12);
    let cutoff_month = total.rem_euclid(12) + 1;
    Some(format!("{cutoff_year:04}-{cutoff_month:02}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn periods_are_utc_calendar_months() {
        assert_eq!(period_for_timestamp(0), "1970-01");
        assert_eq!(period_for_timestamp(1_767_225_599), "2025-12");
        assert_eq!(period_for_timestamp(1_767_225_600), "2026-01");
        assert_eq!(period_for_timestamp(1_798_761_600), "2027-01");
        assert_eq!(period_for_timestamp(1_798_761_599), "2026-12");
    }

    #[test]
    fn policy_words_round_trip() {
        for policy in [Policy::None, Policy::Notify, Policy::HttpLimit] {
            assert_eq!(Policy::parse(policy.as_str()), Some(policy));
        }
        assert_eq!(Policy::parse("suspend"), None);
        assert_eq!(limit_bytes(2), 2 * 1024 * 1024);
        assert_eq!(limit_bytes(0), 0);
    }

    #[test]
    fn retention_cutoff_keeps_requested_months() {
        let now = 1_798_761_600; // 2027-01-01 UTC
        assert_eq!(retention_cutoff_period(now, 0), None);
        assert_eq!(retention_cutoff_period(now, 1), Some("2027-01".to_string()));
        assert_eq!(
            retention_cutoff_period(now, 12),
            Some("2026-02".to_string())
        );
        assert_eq!(
            retention_cutoff_period(now, 13),
            Some("2026-01".to_string())
        );
    }

    #[test]
    fn parses_nginx_json_lines_and_skips_malformed() {
        let line = r#"{"ts":1765800000.75,"host":"Shop.Example.COM.","uri":"/index.php?x=1","status":200,"bytes":1234}"#;
        let entry = parse_log_line(line).unwrap();
        assert_eq!(entry.timestamp, 1_765_800_000);
        assert_eq!(entry.host, "shop.example.com");
        assert_eq!(entry.uri, "/index.php?x=1");
        assert_eq!(entry.bytes, 1234);
        for bad in [
            "not json",
            r#"{"ts":-1,"host":"a","uri":"/","status":200,"bytes":1}"#,
            r#"{"ts":"x","host":"a","uri":"/","status":200,"bytes":1}"#,
            r#"{"ts":1,"host":"a","uri":"/","status":200,"bytes":-1}"#,
            r#"[]"#,
        ] {
            assert!(parse_log_line(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn attributes_hosts_wildcards_and_files_routes() {
        let mut owners = HashMap::new();
        owners.insert("shop.example.com".to_string(), 30_000);
        owners.insert("*.wild.example".to_string(), 30_001);
        let mut users = HashMap::new();
        users.insert("shop".to_string(), 30_000);
        users.insert("blog".to_string(), 30_001);
        let entry = |host: &str, uri: &str| LogEntry {
            timestamp: 1,
            host: host.to_string(),
            uri: uri.to_string(),
            bytes: 100,
        };
        assert_eq!(
            attribute_user(&entry("shop.example.com", "/"), &owners, &users),
            Some(30_000)
        );
        assert_eq!(
            attribute_user(&entry("a.wild.example", "/"), &owners, &users),
            Some(30_001)
        );
        assert_eq!(
            attribute_user(
                &entry("panel.example.com", "/files/blog/x?y=1"),
                &owners,
                &users
            ),
            Some(30_001)
        );
        assert_eq!(
            attribute_user(
                &entry("panel.example.com", "/files/missing/"),
                &owners,
                &users
            ),
            None
        );
        assert_eq!(
            attribute_user(
                &entry("panel.example.com", "/adminer/shop/"),
                &owners,
                &users
            ),
            None
        );
        let line =
            r#"{"ts":1,"host":"panel.example.com","uri":"/files/shop/a","status":200,"bytes":50}"#;
        assert_eq!(
            account_line(line, &owners, &users),
            Some((30_000, "1970-01".to_string(), 50))
        );
    }
}
