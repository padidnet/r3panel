//! PHP-FPM runtime inventory: versions, EOL, pool limits, live master/worker
//! process state and bounded log tails. Read-only and safe for the unprivileged
//! panel process (all reads tolerate missing/unreadable host paths).

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use serde_json::{json, Value};

use crate::config::Config;
use crate::packages;
use crate::store::{self, StoreError};

/// Maximum bytes read from each log tail.
const LOG_TAIL_BYTES: u64 = 8192;
/// Maximum log lines returned per tail.
const LOG_TAIL_LINES: usize = 40;

/// PHP EOL lifecycle information.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EolInfo {
    /// `active`, `security`, `eol`, or `unknown`.
    pub status: String,
    /// End of active support (ISO date, empty when unknown).
    pub active_end: String,
    /// End of security support (ISO date, empty when unknown).
    pub security_end: String,
}

/// One PHP-FPM pool (one user/version pair).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PoolRuntime {
    /// Owning user id.
    pub user_id: i64,
    /// Owning username.
    pub username: String,
    /// PHP version.
    pub php: String,
    /// Effective PHP mode (`shared` or `isolated`).
    pub mode: String,
    /// Configured `pm.max_children`.
    pub max_children: u32,
    /// Generated pool config path.
    pub config_path: String,
    /// Whether the generated pool config exists.
    pub config_exists: bool,
    /// Isolated unit name (empty for shared pools).
    pub unit: String,
    /// Live master pid when found.
    pub master_pid: Option<u32>,
    /// Whether the master process is alive.
    pub running: bool,
    /// Count of live children in this pool.
    pub active_children: u32,
    /// Resident memory of live children in bytes.
    pub memory_bytes: u64,
    /// Pool config exists but the master is not running.
    pub failed: bool,
    /// Slow request log path.
    pub slowlog_path: String,
    /// PHP error log path.
    pub error_log_path: String,
    /// Bounded tail of the slow log.
    pub slowlog_tail: Vec<String>,
    /// Bounded tail of the PHP error log.
    pub error_log_tail: Vec<String>,
}

/// One configured PHP version and its FPM service state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionRuntime {
    /// PHP version string.
    pub version: String,
    /// Configured CLI binary path.
    pub binary: String,
    /// Whether the CLI binary exists.
    pub binary_exists: bool,
    /// Configured FPM service name.
    pub service: String,
    /// Live shared FPM master pid.
    pub master_pid: Option<u32>,
    /// Whether the shared FPM master is running.
    pub running: bool,
    /// Actually installed/enabled baseline modules.
    pub installed_extensions: Vec<String>,
    /// Baseline modules missing from the host.
    pub missing_baseline: Vec<String>,
    /// EOL lifecycle status.
    pub eol_status: String,
    /// End of active support.
    pub active_end: String,
    /// End of security support.
    pub security_end: String,
    /// Number of pool configs for this version.
    pub pool_count: usize,
    /// Number of failed pools for this version.
    pub failed_pools: usize,
    /// Total live children across pools for this version.
    pub active_children: u32,
    /// Resident memory of live children in bytes.
    pub memory_bytes: u64,
    /// Shared FPM error log path.
    pub error_log_path: String,
}

/// Full PHP runtime snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeInfo {
    /// Snapshot timestamp.
    pub generated_at: i64,
    /// Configured PHP versions.
    pub versions: Vec<VersionRuntime>,
    /// User pools across configured versions.
    pub pools: Vec<PoolRuntime>,
}

#[derive(Debug, Clone, Default)]
struct ProcEntry {
    ppid: u32,
    pool: Option<String>,
    rss_bytes: u64,
}

fn now_date(now: i64) -> (i32, u32, u32) {
    let days = now.div_euclid(86_400);
    // Howard Hinnant's civil_from_days algorithm.
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let mut y = yoe as i32 + (era * 400) as i32;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    if m <= 2 {
        y += 1;
    }
    (y, m as u32, d as u32)
}

fn parse_date(value: &str) -> Option<(i32, u32, u32)> {
    let mut parts = value.split('-');
    let year = parts.next()?.parse().ok()?;
    let month = parts.next()?.parse().ok()?;
    let day = parts.next()?.parse().ok()?;
    Some((year, month, day))
}

/// Compute PHP lifecycle status from the supported-version table.
pub fn eol_info(version: &str, now: i64) -> EolInfo {
    let (active_end, security_end) = match version.trim() {
        "7.4" => ("2021-11-28", "2022-11-28"),
        "8.0" => ("2022-11-26", "2023-11-26"),
        "8.1" => ("2023-11-25", "2025-12-31"),
        "8.2" => ("2024-12-31", "2026-12-31"),
        "8.3" => ("2025-12-31", "2027-12-31"),
        "8.4" => ("2026-12-31", "2028-12-31"),
        "8.5" => ("2027-12-31", "2029-12-31"),
        _ => {
            return EolInfo {
                status: "unknown".to_string(),
                active_end: String::new(),
                security_end: String::new(),
            }
        }
    };
    let today = now_date(now);
    let active = parse_date(active_end).unwrap_or((0, 0, 0));
    let security = parse_date(security_end).unwrap_or((0, 0, 0));
    let status = if today > security {
        "eol"
    } else if today > active {
        "security"
    } else {
        "active"
    };
    EolInfo {
        status: status.to_string(),
        active_end: active_end.to_string(),
        security_end: security_end.to_string(),
    }
}

fn read_small(path: &str) -> Option<String> {
    let mut file = fs::File::open(path).ok()?;
    let mut bytes = Vec::new();
    file.by_ref().take(4096).read_to_end(&mut bytes).ok()?;
    String::from_utf8(bytes).ok()
}

fn read_pid(path: &Path) -> Option<u32> {
    let text = fs::read_to_string(path).ok()?;
    let pid: u32 = text.trim().parse().ok()?;
    if pid > 1 && Path::new(&format!("/proc/{pid}")).is_dir() {
        Some(pid)
    } else {
        None
    }
}

fn read_tail_lines(path: &str) -> Vec<String> {
    let Ok(mut file) = fs::File::open(path) else {
        return Vec::new();
    };
    let metadata = match file.metadata() {
        Ok(metadata) if metadata.is_file() => metadata,
        _ => return Vec::new(),
    };
    let length = metadata.len();
    if length > LOG_TAIL_BYTES {
        let _ = file.seek(SeekFrom::Start(length - LOG_TAIL_BYTES));
    }
    let mut bytes = Vec::new();
    if file.take(LOG_TAIL_BYTES).read_to_end(&mut bytes).is_err() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&bytes);
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    if lines.len() > LOG_TAIL_LINES {
        lines = lines.split_off(lines.len() - LOG_TAIL_LINES);
    }
    lines
}

fn proc_rss_bytes(pid: u32) -> u64 {
    let Ok(text) = fs::read_to_string(format!("/proc/{pid}/status")) else {
        return 0;
    };
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            return rest
                .split_whitespace()
                .next()
                .and_then(|value| value.parse::<u64>().ok())
                .unwrap_or(0)
                .saturating_mul(1024);
        }
    }
    0
}

fn proc_ppid(pid: u32) -> u32 {
    let Ok(text) = fs::read_to_string(format!("/proc/{pid}/stat")) else {
        return 0;
    };
    let Some(after) = text.rsplit_once(')').map(|(_, rest)| rest.trim()) else {
        return 0;
    };
    // Fields after `)`: state ppid ...
    let mut fields = after.split_whitespace();
    let _state = fields.next();
    fields
        .next()
        .and_then(|value| value.parse().ok())
        .unwrap_or(0)
}

fn scan_processes() -> BTreeMap<u32, ProcEntry> {
    let mut entries = BTreeMap::new();
    let Ok(directory) = fs::read_dir("/proc") else {
        return entries;
    };
    for item in directory.flatten() {
        let Some(name) = item.file_name().to_str().map(str::to_string) else {
            continue;
        };
        let Ok(pid) = name.parse::<u32>() else {
            continue;
        };
        if pid <= 1 {
            continue;
        }
        let Ok(raw) = fs::read(format!("/proc/{pid}/cmdline")) else {
            continue;
        };
        if raw.is_empty() {
            continue;
        }
        let cmdline = raw
            .split(|byte| *byte == 0)
            .map(|part| String::from_utf8_lossy(part).into_owned())
            .collect::<Vec<_>>()
            .join(" ");
        let pool = cmdline
            .split_once("php-fpm: pool ")
            .map(|(_, rest)| {
                rest.trim()
                    .split_whitespace()
                    .next()
                    .unwrap_or("")
                    .to_string()
            })
            .filter(|value| !value.is_empty());
        entries.insert(
            pid,
            ProcEntry {
                ppid: proc_ppid(pid),
                pool,
                rss_bytes: proc_rss_bytes(pid),
            },
        );
    }
    entries
}

fn find_master(processes: &BTreeMap<u32, ProcEntry>, pid_file: &Path, needle: &str) -> Option<u32> {
    if let Some(pid) = read_pid(pid_file) {
        return Some(pid);
    }
    for (pid, entry) in processes {
        if entry.pool.is_none() && entry.ppid != 0 {
            let Ok(raw) = fs::read(format!("/proc/{pid}/cmdline")) else {
                continue;
            };
            let cmdline = raw
                .split(|byte| *byte == 0)
                .map(|part| String::from_utf8_lossy(part).into_owned())
                .collect::<Vec<_>>()
                .join(" ");
            if cmdline.contains("master process") && cmdline.contains(needle) {
                return Some(*pid);
            }
        }
    }
    None
}

fn pool_process_stats(
    processes: &BTreeMap<u32, ProcEntry>,
    master: Option<u32>,
    pool: &str,
) -> (u32, u64) {
    let Some(master) = master else {
        return (0, 0);
    };
    let mut count = 0u32;
    let mut memory = 0u64;
    for entry in processes.values() {
        if entry.ppid == master && entry.pool.as_deref() == Some(pool) {
            count = count.saturating_add(1);
            memory = memory.saturating_add(entry.rss_bytes);
        }
    }
    (count, memory)
}

fn effective_for(
    store: &store::Store,
    user: &store::User,
) -> Result<packages::EffectiveLimits, StoreError> {
    let package = match user.package_id {
        Some(id) => store.package_by_id(id)?,
        None => None,
    };
    let overrides = store.user_overrides(user.id)?;
    Ok(packages::resolve(
        user.quota_mb,
        user.quota_inodes,
        &user.php,
        package.as_ref(),
        &overrides,
    ))
}

/// Build a read-only PHP runtime snapshot.
pub fn runtime(store: &store::Store, config: &Config, now: i64) -> Result<RuntimeInfo, StoreError> {
    let processes = scan_processes();
    let users = store.users()?;
    let domains = store.domains()?;
    let mut versions = Vec::new();
    let mut pools = Vec::new();

    let mut shared_masters: BTreeMap<String, Option<u32>> = BTreeMap::new();
    for version in &config.php_versions {
        let binary = config.php_cli_bin.replace("{version}", version);
        let binary_exists = Path::new(&binary).is_file();
        let service = config.php_fpm_service.replace("{version}", version);
        let pid_file = Path::new(&format!("/run/php/php{version}-fpm.pid")).to_path_buf();
        let master_pid = find_master(&processes, &pid_file, &format!("/etc/php/{version}/fpm/"));
        shared_masters.insert(version.clone(), master_pid);
        let installed = crate::php::global_extensions(version);
        let missing_baseline: Vec<String> = crate::php::BASELINE_EXTENSIONS
            .iter()
            .filter(|name| !installed.iter().any(|module| module == *name))
            .map(|name| (*name).to_string())
            .collect();
        let eol = eol_info(version, now);
        versions.push(VersionRuntime {
            version: version.clone(),
            binary,
            binary_exists,
            service,
            master_pid,
            running: master_pid.is_some(),
            installed_extensions: installed,
            missing_baseline,
            eol_status: eol.status,
            active_end: eol.active_end,
            security_end: eol.security_end,
            pool_count: 0,
            failed_pools: 0,
            active_children: 0,
            memory_bytes: 0,
            error_log_path: format!("/var/log/php{version}-fpm.log"),
        });
    }

    for user in users
        .iter()
        .filter(|user| !matches!(user.state.as_str(), "deleted" | "deleting"))
    {
        let limits = effective_for(store, user)?;
        if !limits.php_enabled {
            continue;
        }
        let mut used_versions: BTreeSet<String> = domains
            .iter()
            .filter(|domain| domain.user_id == user.id && domain.target_kind == "php")
            .map(|domain| domain.php.clone())
            .collect();
        if config.php_versions.contains(&user.php) {
            used_versions.insert(user.php.clone());
        }
        let uid = u32::try_from(user.id).unwrap_or(0);
        for version in used_versions {
            if !config.php_versions.contains(&version) {
                continue;
            }
            let isolated = limits.php_mode == "isolated";
            let (config_path, unit) = if isolated {
                (
                    crate::names::isolated_php_config_dir(&user.username, &version)
                        .join("php-fpm.conf"),
                    crate::names::isolated_php_service(&user.username, &version),
                )
            } else {
                (
                    crate::plan::pool_path(config, &version, &user.username),
                    String::new(),
                )
            };
            let config_exists = config_path.is_file();
            let master_pid = if isolated {
                let pid_file = crate::names::run_dir(&config.run_dir, &user.username)
                    .join(format!("php-fpm-{version}.pid"));
                find_master(
                    &processes,
                    &pid_file,
                    &format!("/etc/r3panel/php/{}-{version}/", user.username),
                )
            } else {
                shared_masters.get(&version).copied().flatten()
            };
            let running = master_pid.is_some();
            let (active_children, memory_bytes) = pool_process_stats(
                &processes,
                master_pid,
                &crate::names::unix_user(&user.username),
            );
            let run = crate::names::run_dir(&config.run_dir, &user.username);
            let slowlog_path = run
                .join(format!("php-fpm-{version}-slow.log"))
                .display()
                .to_string();
            let error_log_path = run
                .join(format!("php-fpm-{version}-error.log"))
                .display()
                .to_string();
            pools.push(PoolRuntime {
                user_id: user.id,
                username: user.username.clone(),
                php: version.clone(),
                mode: limits.php_mode.clone(),
                max_children: crate::plan::pool_max_children(&limits),
                config_path: config_path.display().to_string(),
                config_exists,
                unit,
                master_pid,
                running,
                active_children,
                memory_bytes,
                failed: config_exists && !running,
                slowlog_path: slowlog_path.clone(),
                error_log_path: error_log_path.clone(),
                slowlog_tail: if uid == 0 {
                    Vec::new()
                } else {
                    read_tail_lines(&slowlog_path)
                },
                error_log_tail: if uid == 0 {
                    Vec::new()
                } else {
                    read_tail_lines(&error_log_path)
                },
            });
        }
    }

    for version in &mut versions {
        for pool in pools.iter().filter(|pool| pool.php == version.version) {
            version.pool_count += 1;
            if pool.failed {
                version.failed_pools += 1;
            }
            version.active_children = version.active_children.saturating_add(pool.active_children);
            version.memory_bytes = version.memory_bytes.saturating_add(pool.memory_bytes);
        }
    }

    Ok(RuntimeInfo {
        generated_at: now,
        versions,
        pools,
    })
}

/// Present a runtime snapshot as JSON for API/CLI/WebUI.
pub fn runtime_json(runtime: &RuntimeInfo) -> Value {
    json!({
        "generated_at": runtime.generated_at,
        "versions": runtime.versions.iter().map(|version| json!({
            "version": version.version,
            "binary": version.binary,
            "binary_exists": version.binary_exists,
            "service": version.service,
            "master_pid": version.master_pid,
            "running": version.running,
            "installed_extensions": version.installed_extensions,
            "missing_baseline": version.missing_baseline,
            "eol_status": version.eol_status,
            "active_end": version.active_end,
            "security_end": version.security_end,
            "pool_count": version.pool_count,
            "failed_pools": version.failed_pools,
            "active_children": version.active_children,
            "memory_bytes": version.memory_bytes,
            "error_log_path": version.error_log_path,
        })).collect::<Vec<_>>(),
        "pools": runtime.pools.iter().map(|pool| json!({
            "user_id": pool.user_id,
            "username": pool.username,
            "php": pool.php,
            "mode": pool.mode,
            "max_children": pool.max_children,
            "config_path": pool.config_path,
            "config_exists": pool.config_exists,
            "unit": pool.unit,
            "master_pid": pool.master_pid,
            "running": pool.running,
            "active_children": pool.active_children,
            "memory_bytes": pool.memory_bytes,
            "failed": pool.failed,
            "slowlog_path": pool.slowlog_path,
            "error_log_path": pool.error_log_path,
            "slowlog_tail": pool.slowlog_tail,
            "error_log_tail": pool.error_log_tail,
        })).collect::<Vec<_>>(),
    })
}

/// Short human-readable status line.
pub fn runtime_summary(runtime: &RuntimeInfo) -> String {
    format!(
        "php versions={} pools={} failed_pools={} active_children={}",
        runtime.versions.len(),
        runtime.pools.len(),
        runtime.pools.iter().filter(|pool| pool.failed).count(),
        runtime
            .pools
            .iter()
            .map(|pool| pool.active_children)
            .sum::<u32>()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lifecycle_status_uses_active_and_security_dates() {
        let now = 1_798_502_400; // 2026-12-29 UTC
        assert_eq!(eol_info("8.2", now).status, "security");
        assert_eq!(eol_info("8.3", now).status, "active");
        assert_eq!(eol_info("8.1", now).status, "eol");
        assert_eq!(eol_info("9.9", now).status, "unknown");
        assert_eq!(eol_info("8.2", now).security_end, "2026-12-31");
    }

    #[test]
    fn tail_reading_is_bounded_and_missing_paths_are_empty() {
        let path = std::env::temp_dir().join(format!("r3panel-php-tail-{}", std::process::id()));
        fs::write(&path, b"one\ntwo\nthree\n").unwrap();
        let lines = read_tail_lines(path.to_str().unwrap());
        assert_eq!(lines, vec!["one", "two", "three"]);
        let _ = fs::remove_file(path);
        assert!(read_tail_lines("/nonexistent/r3panel-php.log").is_empty());
    }
}
