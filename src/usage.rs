//! Pure parsers for per-user resource usage measurements.

/// Parse GNU `du -sk <path>` output into allocated bytes.
pub fn parse_du_kib(output: &str) -> Option<u64> {
    let kib = output.split_whitespace().next()?.parse::<u64>().ok()?;
    kib.checked_mul(1024)
}

/// Parse MariaDB `--batch --skip-column-names` database size rows into
/// `(database_name, bytes)` pairs, keeping only the given user's prefix.
pub fn parse_database_sizes(output: &str, username: &str) -> Vec<(String, u64)> {
    let prefix = format!("{username}_");
    let mut sizes = Vec::new();
    for line in output.lines() {
        let mut fields = line.split('\t');
        let Some(name) = fields.next() else { continue };
        let Some(bytes) = fields
            .next()
            .and_then(|value| value.trim().parse::<u64>().ok())
        else {
            continue;
        };
        if !name.starts_with(&prefix) {
            continue;
        }
        if crate::databases::validate_stored_name(username, name).is_err() {
            continue;
        }
        sizes.push((name.to_string(), bytes));
    }
    sizes.sort_by(|left, right| left.0.cmp(&right.0));
    sizes.dedup_by(|left, right| left.0 == right.0);
    sizes
}

/// Parsed cgroup v2 counters for a user's slice.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CgroupCounters {
    /// CPU usage in microseconds.
    pub cpu_usage_usec: u64,
    /// Current memory in bytes.
    pub memory_bytes: u64,
    /// Current task count.
    pub tasks: u64,
    /// Block IO read bytes.
    pub io_read_bytes: u64,
    /// Block IO write bytes.
    pub io_write_bytes: u64,
}

/// Parse cgroup v2 `cpu.stat` text for `usage_usec`.
pub fn parse_cpu_stat(text: &str) -> u64 {
    text.lines()
        .find_map(|line| {
            let mut parts = line.split_whitespace();
            (parts.next()? == "usage_usec")
                .then(|| parts.next()?.parse::<u64>().ok())
                .flatten()
        })
        .unwrap_or(0)
}

/// Parse cgroup v2 `io.stat` lines and sum `rbytes` / `wbytes`.
pub fn parse_io_stat(text: &str) -> (u64, u64) {
    let mut read = 0_u64;
    let mut write = 0_u64;
    for line in text.lines() {
        for field in line.split_whitespace().skip(1) {
            let Some((key, value)) = field.split_once('=') else {
                continue;
            };
            let Ok(parsed) = value.parse::<u64>() else {
                continue;
            };
            match key {
                "rbytes" => read = read.saturating_add(parsed),
                "wbytes" => write = write.saturating_add(parsed),
                _ => {}
            }
        }
    }
    (read, write)
}

/// Parse one scalar cgroup file value (missing/invalid becomes zero).
pub fn parse_cgroup_u64(text: &str) -> u64 {
    text.trim().parse::<u64>().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_du_and_database_sizes() {
        assert_eq!(parse_du_kib("2048\t/home/shop\n"), Some(2_097_152));
        assert_eq!(parse_du_kib("bad"), None);
        let text = "mysql\t100\nshop_db\t4096\nshop_shopdb\t8192\nother_db\t99\nshop_bad-name\t1\n";
        assert_eq!(
            parse_database_sizes(text, "shop"),
            vec![
                ("shop_db".to_string(), 4096),
                ("shop_shopdb".to_string(), 8192)
            ]
        );
    }

    #[test]
    fn parses_cgroup_counters() {
        assert_eq!(
            parse_cpu_stat("usage_usec 123456\nuser_usec 100\nsystem_usec 23\n"),
            123456
        );
        assert_eq!(
            parse_io_stat("8:0 rbytes=100 wbytes=200 rios=1\n8:1 rbytes=50 wbytes=25\n"),
            (150, 225)
        );
        assert_eq!(parse_cgroup_u64("65536\n"), 65536);
        assert_eq!(parse_cgroup_u64("max"), 0);
    }
}
