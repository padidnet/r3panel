//! Shared read-only system and statistics operations for CLI, TUI and API.

use std::fmt;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::accounts::ThrottleCounters;
use crate::{bandwidth, config, packages, queue, secrets, store};

/// Login throttle window in seconds.
pub const LOGIN_WINDOW: i64 = 15 * 60;
/// Maximum failures per username in the window.
pub const LOGIN_ATTEMPTS: u32 = 10;
/// Maximum failures per source address in the window.
pub const LOGIN_IP_ATTEMPTS: u32 = 30;

/// Snapshot of aggregate login throttle counters.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ThrottleSnapshot {
    /// Window length in seconds.
    pub window: i64,
    /// Per-username counters.
    pub users: ThrottleCounters,
    /// Per-username limit.
    pub users_limit: u32,
    /// Per-IP counters.
    pub ips: ThrottleCounters,
    /// Per-IP limit.
    pub ips_limit: u32,
}

/// Overall panel status.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Status {
    /// Binary version.
    pub version: String,
    /// SQLite schema version.
    pub schema_version: i64,
    /// State directory path.
    pub state_dir: String,
    /// Hosting home parent path.
    pub user_root: String,
    /// Runtime directory path.
    pub run_dir: String,
    /// Total user rows.
    pub users_total: usize,
    /// Users in `running`.
    pub users_running: usize,
    /// Users in `stopped`.
    pub users_stopped: usize,
    /// Users in `error`.
    pub users_error: usize,
    /// Disabled users.
    pub users_disabled: usize,
    /// Root-role users.
    pub users_root: usize,
    /// Package definitions.
    pub packages: usize,
    /// Domain bindings.
    pub domains_total: usize,
    /// Verified domains.
    pub domains_verified: usize,
    /// Pending domains.
    pub domains_pending: usize,
    /// Failing domains.
    pub domains_failing: usize,
    /// Active databases.
    pub databases_active: i64,
    /// Databases waiting for deletion.
    pub databases_deleting: i64,
    /// Recorded backup metadata rows.
    pub database_backups: i64,
    /// SSH keys.
    pub ssh_keys: i64,
    /// Cron jobs.
    pub cron_jobs: i64,
    /// Pending queue request ids.
    pub queue_pending: Vec<i64>,
    /// Active rename maintenance jobs.
    pub active_rename_jobs: usize,
    /// Whether the state secret key exists with safe permissions.
    pub secrets_key_ready: bool,
    /// Current UTC month for bandwidth accounting.
    pub bandwidth_period: String,
    /// Total bytes attributed this month across all users.
    pub bandwidth_used_bytes: u64,
    /// Users currently gated by the HTTP-only bandwidth limit.
    pub bandwidth_limited_users: i64,
}

/// Current-month bandwidth usage and effective limit for one user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserBandwidthView {
    /// UTC calendar month (`YYYY-MM`).
    pub period: String,
    /// Bytes attributed in the period.
    pub used_bytes: u64,
    /// Effective package/override monthly allowance in MiB (`0` unlimited).
    pub limit_mb: u64,
    /// Effective allowance converted to bytes (`0` unlimited).
    pub limit_bytes: u64,
    /// Whether no limit applies.
    pub unlimited: bool,
    /// Usage percentage of the limit, or `None` when unlimited.
    pub percent: Option<u64>,
    /// Whether the HTTP-only over-limit marker is active.
    pub limited: bool,
    /// Whether the warning threshold has been recorded this period.
    pub warned: bool,
}

/// Queue and active maintenance jobs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Jobs {
    /// Pending queue user ids.
    pub queue_pending: Vec<i64>,
    /// Active rename jobs.
    pub active_rename_jobs: Vec<store::RenameJob>,
}

/// Shared system read error.
#[derive(Debug)]
pub enum SystemError {
    /// Store access failed.
    Store(store::StoreError),
    /// Account store access failed.
    Accounts(crate::accounts::AccountError),
    /// Queue/state I/O failed.
    Io(std::io::Error),
    /// The requested user does not exist.
    MissingUser(i64),
}

impl fmt::Display for SystemError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Store(error) => write!(f, "{error}"),
            Self::Accounts(error) => write!(f, "{error}"),
            Self::Io(error) => write!(f, "{error}"),
            Self::MissingUser(id) => write!(f, "user {id} does not exist"),
        }
    }
}

impl std::error::Error for SystemError {}

impl From<store::StoreError> for SystemError {
    fn from(error: store::StoreError) -> Self {
        Self::Store(error)
    }
}

impl From<crate::accounts::AccountError> for SystemError {
    fn from(error: crate::accounts::AccountError) -> Self {
        Self::Accounts(error)
    }
}

impl From<std::io::Error> for SystemError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

/// Current unix timestamp.
pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0)
}

/// Build aggregate status from panel state and runtime paths.
pub fn status(store: &store::Store, config: &config::Config) -> Result<Status, SystemError> {
    let users = store.users()?;
    let domains = store.domains()?;
    let (databases_active, databases_deleting) = store.database_counts()?;
    let packages = store.packages()?.len();
    let bandwidth_period = bandwidth::current_period(now());
    let (bandwidth_used_bytes, bandwidth_limited_users) =
        store.bandwidth_summary(&bandwidth_period)?;
    Ok(Status {
        version: env!("CARGO_PKG_VERSION").to_string(),
        schema_version: store.schema_version()?,
        state_dir: config.state_dir.display().to_string(),
        user_root: config.user_root.display().to_string(),
        run_dir: config.run_dir.display().to_string(),
        users_total: users.len(),
        users_running: users.iter().filter(|user| user.state == "running").count(),
        users_stopped: users.iter().filter(|user| user.state == "stopped").count(),
        users_error: users.iter().filter(|user| user.state == "error").count(),
        users_disabled: users.iter().filter(|user| user.disabled).count(),
        users_root: users.iter().filter(|user| user.role == "root").count(),
        packages,
        domains_total: domains.len(),
        domains_verified: domains
            .iter()
            .filter(|domain| domain.status == "verified")
            .count(),
        domains_pending: domains
            .iter()
            .filter(|domain| domain.status == "pending")
            .count(),
        domains_failing: domains
            .iter()
            .filter(|domain| domain.status == "failing")
            .count(),
        databases_active,
        databases_deleting,
        database_backups: store.backup_count()?,
        ssh_keys: store.key_count()?,
        cron_jobs: store.cron_job_count()?,
        queue_pending: queue::pending(&config.run_dir)?,
        active_rename_jobs: store.active_rename_jobs()?.len(),
        secrets_key_ready: secrets::key_file_is_secure(&config.state_dir),
        bandwidth_period,
        bandwidth_used_bytes,
        bandwidth_limited_users,
    })
}

/// Read aggregate login-throttle metrics for the current window.
pub fn throttle_snapshot(store: &store::Store, now: i64) -> Result<ThrottleSnapshot, SystemError> {
    let cutoff = now - LOGIN_WINDOW;
    Ok(ThrottleSnapshot {
        window: LOGIN_WINDOW,
        users: store.user_throttle_metrics(cutoff, LOGIN_ATTEMPTS)?,
        users_limit: LOGIN_ATTEMPTS,
        ips: store.ip_throttle_metrics(cutoff, LOGIN_IP_ATTEMPTS)?,
        ips_limit: LOGIN_IP_ATTEMPTS,
    })
}

/// Read current-month bandwidth usage and effective limit for one user.
pub fn user_bandwidth(
    store: &store::Store,
    user_id: i64,
    now: i64,
) -> Result<UserBandwidthView, SystemError> {
    let user = store
        .user(user_id)?
        .ok_or(SystemError::MissingUser(user_id))?;
    let package = match user.package_id {
        Some(id) => store.package_by_id(id)?,
        None => None,
    };
    let overrides = store.user_overrides(user.id)?;
    let effective = packages::resolve(
        user.quota_mb,
        user.quota_inodes,
        &user.php,
        package.as_ref(),
        &overrides,
    );
    let period = bandwidth::current_period(now);
    let record = store
        .bandwidth_record(user.id, &period)?
        .unwrap_or(store::BandwidthRecord {
            user_id: user.id,
            bytes: 0,
            limited_at: None,
            warned_period: None,
        });
    let limit_mb = effective.bandwidth_mb;
    let limit_bytes = bandwidth::limit_bytes(limit_mb);
    let unlimited = limit_mb == 0;
    let percent = if limit_bytes == 0 {
        None
    } else {
        Some((u128::from(record.bytes) * 100 / u128::from(limit_bytes)) as u64)
    };
    let warned = record.warned_period.as_deref() == Some(period.as_str());
    let limited = record
        .limited_at
        .is_some_and(|timestamp| bandwidth::current_period(timestamp) == period);
    Ok(UserBandwidthView {
        period,
        used_bytes: record.bytes,
        limit_mb,
        limit_bytes,
        unlimited,
        percent,
        limited,
        warned,
    })
}

/// Render throttle counters in Prometheus 0.0.4 text format.
pub fn render_prometheus(snapshot: &ThrottleSnapshot) -> String {
    let mut out = String::new();
    out.push_str("# HELP r3panel_login_throttle_window_seconds Login throttle window.\n");
    out.push_str("# TYPE r3panel_login_throttle_window_seconds gauge\n");
    out.push_str(&format!(
        "r3panel_login_throttle_window_seconds {}\n",
        snapshot.window
    ));
    out.push_str("# HELP r3panel_login_throttle_limit Failures allowed in the window.\n");
    out.push_str("# TYPE r3panel_login_throttle_limit gauge\n");
    counter_line(&mut out, "limit", "username", snapshot.users_limit as i64);
    counter_line(&mut out, "limit", "ip", snapshot.ips_limit as i64);
    out.push_str("# HELP r3panel_login_throttle_tracked Active throttle keys.\n");
    out.push_str("# TYPE r3panel_login_throttle_tracked gauge\n");
    counter_line(&mut out, "tracked", "username", snapshot.users.tracked);
    counter_line(&mut out, "tracked", "ip", snapshot.ips.tracked);
    out.push_str("# HELP r3panel_login_throttle_blocked Active keys at or above the limit.\n");
    out.push_str("# TYPE r3panel_login_throttle_blocked gauge\n");
    counter_line(&mut out, "blocked", "username", snapshot.users.blocked);
    counter_line(&mut out, "blocked", "ip", snapshot.ips.blocked);
    out.push_str("# HELP r3panel_login_throttle_failures Failures across active keys.\n");
    out.push_str("# TYPE r3panel_login_throttle_failures gauge\n");
    counter_line(&mut out, "failures", "username", snapshot.users.failures);
    counter_line(&mut out, "failures", "ip", snapshot.ips.failures);
    out
}

fn counter_line(out: &mut String, metric: &str, scope: &str, value: i64) {
    out.push_str(&format!(
        "r3panel_login_throttle_{metric}{{scope=\"{scope}\"}} {value}\n"
    ));
}

/// Latest audit records.
pub fn audit(store: &store::Store, limit: u32) -> Result<Vec<store::AuditEntry>, SystemError> {
    Ok(store.audit_entries(limit)?)
}

/// Queue and active rename maintenance jobs.
pub fn jobs(store: &store::Store, config: &config::Config) -> Result<Jobs, SystemError> {
    Ok(Jobs {
        queue_pending: queue::pending(&config.run_dir)?,
        active_rename_jobs: store.active_rename_jobs()?,
    })
}
