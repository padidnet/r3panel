//! Shared read-only system and statistics operations for CLI, TUI and API.

use std::collections::BTreeMap;
use std::fmt;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::accounts::ThrottleCounters;
use crate::{bandwidth, config, packages, queue, secrets, store, update_job};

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

/// Operational metrics shared by the JSON metrics endpoint and CLI.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OperationalMetrics {
    /// Total user rows.
    pub users_total: usize,
    /// Users grouped by lifecycle state.
    pub users_by_state: BTreeMap<String, usize>,
    /// Disabled users.
    pub users_disabled: usize,
    /// Root-role users.
    pub users_root: usize,
    /// Total domain bindings.
    pub domains_total: usize,
    /// Domains grouped by advisory verification status.
    pub domains_by_status: BTreeMap<String, usize>,
    /// Current UTC month for bandwidth accounting.
    pub bandwidth_period: String,
    /// Total bytes attributed this month.
    pub bandwidth_used_bytes: u64,
    /// Users currently gated by the HTTP-only bandwidth limit.
    pub bandwidth_limited_users: i64,
    /// Pending helper queue requests.
    pub queue_pending: usize,
    /// Active rename maintenance jobs.
    pub active_rename_jobs: usize,
    /// Aggregate usage snapshot capacity bytes.
    pub disk_bytes: u64,
    /// Aggregate usage snapshot database bytes.
    pub database_bytes: u64,
    /// Users currently restricted by database quota.
    pub database_restricted_users: u64,
    /// Stored usage snapshots.
    pub usage_snapshots: u64,
    /// Total configured app workers.
    pub apps_total: u64,
    /// Enabled app workers.
    pub apps_enabled: u64,
    /// Active Composer deployment jobs.
    pub app_deployments_active: u64,
    /// Active account backup/restore jobs.
    pub account_backups_active: u64,
    /// Persistent helper-run state.
    pub helper: store::HelperState,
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
    /// Users in `suspended`.
    pub users_suspended: usize,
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

/// Latest per-user resource usage with effective quota comparison.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserUsageView {
    /// Owning user id.
    pub user_id: i64,
    /// Allocated home bytes including backups and logs.
    pub disk_bytes: u64,
    /// MariaDB database bytes for active databases.
    pub database_bytes: u64,
    /// Combined home + database bytes.
    pub total_bytes: u64,
    /// Effective account quota in MiB (`0` unlimited).
    pub quota_mb: u64,
    /// Effective account quota in bytes (`0` unlimited).
    pub quota_bytes: u64,
    /// Usage percent of the combined quota, or `None` when unlimited.
    pub percent: Option<u64>,
    /// Whether home + database bytes exceed the combined quota.
    pub over_quota: bool,
    /// Whether database write restrictions are active from quota enforcement.
    pub database_over_quota: bool,
    /// Slice CPU usage in microseconds.
    pub cpu_usage_usec: u64,
    /// Current slice memory bytes.
    pub memory_bytes: u64,
    /// Current slice task count.
    pub tasks: u64,
    /// Slice read bytes.
    pub io_read_bytes: u64,
    /// Slice write bytes.
    pub io_write_bytes: u64,
    /// App log bytes under `app_log_dir/<username>`.
    pub app_log_bytes: u64,
    /// Cron log bytes under `<home>/logs/cron`.
    pub cron_log_bytes: u64,
    /// Snapshot timestamp (`0` when never measured).
    pub updated_at: i64,
}

/// Installed/latest version state and latest control-plane update job.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UpdateStatus {
    /// Running r3panel binary version.
    pub current_version: String,
    /// Last helper-backed latest-version check state.
    pub check: store::UpdateCheck,
    /// Most recent update job, if any.
    pub latest_job: Option<store::UpdateJob>,
    /// Latest bounded terminal log lines for the most recent update job.
    pub latest_logs: Vec<store::UpdateJobLog>,
}

impl UpdateStatus {
    /// Last successfully resolved published release version, if known.
    pub fn latest_version(&self) -> Option<&str> {
        (!self.check.latest_version.is_empty()).then_some(self.check.latest_version.as_str())
    }

    /// Whether the latest known release is newer than the running binary.
    pub fn update_available(&self) -> bool {
        self.latest_version()
            .is_some_and(|latest| update_job::is_newer(latest, &self.current_version))
    }

    /// Whether a check request or update job is currently active.
    pub fn active(&self) -> bool {
        matches!(self.check.status.as_str(), "pending" | "running")
            || self
                .latest_job
                .as_ref()
                .is_some_and(|job| matches!(job.status.as_str(), "pending" | "running"))
    }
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
        users_suspended: users
            .iter()
            .filter(|user| user.state == "suspended")
            .count(),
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

/// Read installed/latest version state and the latest update job/check.
pub fn update_status(store: &store::Store) -> Result<UpdateStatus, SystemError> {
    let latest_job = store.latest_update_job()?;
    let latest_logs = match &latest_job {
        Some(job) => store.update_job_logs(job.id, update_job::MAX_LOG_LINES)?,
        None => Vec::new(),
    };
    Ok(UpdateStatus {
        current_version: env!("CARGO_PKG_VERSION").to_string(),
        check: store.update_check()?,
        latest_job,
        latest_logs,
    })
}

/// Read operational metrics for users, domains, bandwidth, queue and helper.
pub fn operational_metrics(
    store: &store::Store,
    config: &config::Config,
    now: i64,
) -> Result<OperationalMetrics, SystemError> {
    let users = store.users()?;
    let mut users_by_state = BTreeMap::new();
    for user in &users {
        *users_by_state.entry(user.state.clone()).or_insert(0) += 1;
    }
    let domains = store.domains()?;
    let mut domains_by_status = BTreeMap::new();
    for domain in &domains {
        *domains_by_status.entry(domain.status.clone()).or_insert(0) += 1;
    }
    let period = bandwidth::current_period(now);
    let (bandwidth_used_bytes, bandwidth_limited_users) = store.bandwidth_summary(&period)?;
    let queue_pending = queue::pending(&config.run_dir)?.len();
    let active_rename_jobs = store.active_rename_jobs()?.len();
    let (disk_bytes, database_bytes, database_restricted_users) = store.usage_totals()?;
    let capacity = store.capacity_counts()?;
    Ok(OperationalMetrics {
        users_total: users.len(),
        users_by_state,
        users_disabled: users.iter().filter(|user| user.disabled).count(),
        users_root: users.iter().filter(|user| user.role == "root").count(),
        domains_total: domains.len(),
        domains_by_status,
        bandwidth_period: period,
        bandwidth_used_bytes,
        bandwidth_limited_users,
        queue_pending,
        active_rename_jobs,
        disk_bytes,
        database_bytes,
        database_restricted_users: database_restricted_users.max(0) as u64,
        usage_snapshots: capacity.usage_snapshots,
        apps_total: capacity.apps_total,
        apps_enabled: capacity.apps_enabled,
        app_deployments_active: capacity.app_deployments_active,
        account_backups_active: capacity.account_backups_active,
        helper: store.helper_state()?,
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

/// Read the latest resource usage snapshot for one user.
pub fn user_usage(store: &store::Store, user_id: i64) -> Result<UserUsageView, SystemError> {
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
    let snapshot = store.user_usage(user.id)?.unwrap_or(store::UserUsage {
        user_id: user.id,
        ..store::UserUsage::default()
    });
    let quota_bytes = effective.quota_mb.saturating_mul(1024 * 1024);
    let total_bytes = snapshot.disk_bytes.saturating_add(snapshot.database_bytes);
    let percent = if quota_bytes == 0 {
        None
    } else {
        Some((u128::from(total_bytes) * 100 / u128::from(quota_bytes)) as u64)
    };
    Ok(UserUsageView {
        user_id: user.id,
        disk_bytes: snapshot.disk_bytes,
        database_bytes: snapshot.database_bytes,
        total_bytes,
        quota_mb: effective.quota_mb,
        quota_bytes,
        percent,
        over_quota: quota_bytes > 0 && total_bytes > quota_bytes,
        database_over_quota: snapshot.database_over_quota,
        cpu_usage_usec: snapshot.cpu_usage_usec,
        memory_bytes: snapshot.memory_bytes,
        tasks: snapshot.tasks,
        io_read_bytes: snapshot.io_read_bytes,
        io_write_bytes: snapshot.io_write_bytes,
        app_log_bytes: snapshot.app_log_bytes,
        cron_log_bytes: snapshot.cron_log_bytes,
        updated_at: snapshot.updated_at,
    })
}

/// Render throttle, API, helper, user, domain and bandwidth metrics in
/// Prometheus 0.0.4 text format.
pub fn render_prometheus(
    snapshot: &ThrottleSnapshot,
    operational: &OperationalMetrics,
    api: &crate::metrics::ApiMetrics,
) -> String {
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

    out.push_str(
        "# HELP r3panel_api_requests_total API requests by method, matched route and status.\n",
    );
    out.push_str("# TYPE r3panel_api_requests_total counter\n");
    for row in api.rows() {
        let labels = format!(
            "method=\"{}\",route=\"{}\",status=\"{}\"",
            escape_label(&row.method),
            escape_label(&row.route),
            row.status
        );
        out.push_str(&format!(
            "r3panel_api_requests_total{{{labels}}} {}\n",
            row.count
        ));
    }
    out.push_str("# HELP r3panel_api_request_failures_total API requests with status >= 400.\n");
    out.push_str("# TYPE r3panel_api_request_failures_total counter\n");
    for row in api.rows().into_iter().filter(|row| row.status >= 400) {
        let labels = format!(
            "method=\"{}\",route=\"{}\",status=\"{}\"",
            escape_label(&row.method),
            escape_label(&row.route),
            row.status
        );
        out.push_str(&format!(
            "r3panel_api_request_failures_total{{{labels}}} {}\n",
            row.count
        ));
    }

    out.push_str("# HELP r3panel_helper_queue_pending Pending helper queue requests.\n");
    out.push_str("# TYPE r3panel_helper_queue_pending gauge\n");
    out.push_str(&format!(
        "r3panel_helper_queue_pending {}\n",
        operational.queue_pending
    ));
    out.push_str("# HELP r3panel_helper_active_rename_jobs Active rename maintenance jobs.\n");
    out.push_str("# TYPE r3panel_helper_active_rename_jobs gauge\n");
    out.push_str(&format!(
        "r3panel_helper_active_rename_jobs {}\n",
        operational.active_rename_jobs
    ));
    out.push_str("# HELP r3panel_helper_runs_total Total helper invocations.\n");
    out.push_str("# TYPE r3panel_helper_runs_total counter\n");
    out.push_str(&format!(
        "r3panel_helper_runs_total {}\n",
        operational.helper.total_runs
    ));
    out.push_str("# HELP r3panel_helper_failures_total Total failed helper invocations.\n");
    out.push_str("# TYPE r3panel_helper_failures_total counter\n");
    out.push_str(&format!(
        "r3panel_helper_failures_total {}\n",
        operational.helper.total_failures
    ));
    out.push_str("# HELP r3panel_helper_consecutive_failures Consecutive failed helper runs.\n");
    out.push_str("# TYPE r3panel_helper_consecutive_failures gauge\n");
    out.push_str(&format!(
        "r3panel_helper_consecutive_failures {}\n",
        operational.helper.consecutive_failures
    ));
    out.push_str(
        "# HELP r3panel_helper_last_success_timestamp_seconds Last successful helper run.\n",
    );
    out.push_str("# TYPE r3panel_helper_last_success_timestamp_seconds gauge\n");
    out.push_str(&format!(
        "r3panel_helper_last_success_timestamp_seconds {}\n",
        operational.helper.last_success_at.unwrap_or(0)
    ));
    out.push_str("# HELP r3panel_helper_last_run_timestamp_seconds Last helper finish time.\n");
    out.push_str("# TYPE r3panel_helper_last_run_timestamp_seconds gauge\n");
    out.push_str(&format!(
        "r3panel_helper_last_run_timestamp_seconds {}\n",
        operational.helper.last_finished_at.unwrap_or(0)
    ));

    out.push_str("# HELP r3panel_users_total Total hosting users.\n");
    out.push_str("# TYPE r3panel_users_total gauge\n");
    out.push_str(&format!(
        "r3panel_users_total {}\n",
        operational.users_total
    ));
    out.push_str("# HELP r3panel_users Users by lifecycle state.\n");
    out.push_str("# TYPE r3panel_users gauge\n");
    for state in [
        "starting",
        "running",
        "stopping",
        "stopped",
        "suspended",
        "deleting",
        "deleted",
        "error",
    ] {
        out.push_str(&format!(
            "r3panel_users{{state=\"{state}\"}} {}\n",
            operational.users_by_state.get(state).copied().unwrap_or(0)
        ));
    }
    out.push_str("# HELP r3panel_users_disabled Disabled panel users.\n");
    out.push_str("# TYPE r3panel_users_disabled gauge\n");
    out.push_str(&format!(
        "r3panel_users_disabled {}\n",
        operational.users_disabled
    ));
    out.push_str("# HELP r3panel_users_root Root-role panel users.\n");
    out.push_str("# TYPE r3panel_users_root gauge\n");
    out.push_str(&format!("r3panel_users_root {}\n", operational.users_root));

    out.push_str("# HELP r3panel_domains_total Total domain bindings.\n");
    out.push_str("# TYPE r3panel_domains_total gauge\n");
    out.push_str(&format!(
        "r3panel_domains_total {}\n",
        operational.domains_total
    ));
    out.push_str("# HELP r3panel_domains Domains by advisory verification status.\n");
    out.push_str("# TYPE r3panel_domains gauge\n");
    for status in ["verified", "pending", "failing"] {
        out.push_str(&format!(
            "r3panel_domains{{status=\"{status}\"}} {}\n",
            operational
                .domains_by_status
                .get(status)
                .copied()
                .unwrap_or(0)
        ));
    }

    out.push_str("# HELP r3panel_bandwidth_used_bytes Current-month attributed bytes.\n");
    out.push_str("# TYPE r3panel_bandwidth_used_bytes gauge\n");
    out.push_str(&format!(
        "r3panel_bandwidth_used_bytes{{period=\"{}\"}} {}\n",
        escape_label(&operational.bandwidth_period),
        operational.bandwidth_used_bytes
    ));
    out.push_str("# HELP r3panel_bandwidth_limited_users Users gated by HTTP bandwidth limit.\n");
    out.push_str("# TYPE r3panel_bandwidth_limited_users gauge\n");
    out.push_str(&format!(
        "r3panel_bandwidth_limited_users {}\n",
        operational.bandwidth_limited_users
    ));
    let gauges = [
        (
            "r3panel_usage_snapshots",
            "Stored per-user usage snapshots.",
            operational.usage_snapshots,
        ),
        (
            "r3panel_usage_disk_bytes",
            "Aggregate measured home disk bytes across stored usage snapshots.",
            operational.disk_bytes,
        ),
        (
            "r3panel_usage_database_bytes",
            "Aggregate measured database bytes across stored usage snapshots.",
            operational.database_bytes,
        ),
        (
            "r3panel_usage_database_restricted_users",
            "Users restricted to recovery-only database grants by combined quota.",
            operational.database_restricted_users,
        ),
        (
            "r3panel_apps_total",
            "Total configured long-running app workers.",
            operational.apps_total,
        ),
        (
            "r3panel_apps_enabled",
            "Enabled long-running app workers.",
            operational.apps_enabled,
        ),
        (
            "r3panel_app_deployments_active",
            "Pending or running Composer deployment jobs.",
            operational.app_deployments_active,
        ),
        (
            "r3panel_account_backups_active",
            "Pending or running account backup or restore jobs.",
            operational.account_backups_active,
        ),
    ];
    for (name, help, value) in gauges {
        out.push_str(&format!("# HELP {name} {help}\n"));
        out.push_str(&format!("# TYPE {name} gauge\n"));
        out.push_str(&format!("{name} {value}\n"));
    }
    out
}

fn escape_label(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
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
