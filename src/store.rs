//! Panel state in SQLite with WAL.
//!
//! One writer, short transactions, foreign keys on. The database holds panel
//! state only: hosting users, domains, databases, keys, cron jobs, sessions,
//! audit and idempotency. Database password secrets are stored encrypted; the
//! key lives separately in `<state_dir>/secrets.key`.
//!
//! The immutable username is the OS account/home/database-prefix key; the
//! numeric id remains the internal uid/gid and relational key.

use std::fmt;
use std::path::Path;

use rusqlite::{params, Connection, ErrorCode, OptionalExtension, Row};

use crate::packages::{Package, PackageFields, UserOverrides};
use crate::{hosting, secrets};

#[cfg(test)]
const SCHEMA_V1: &str = include_str!("../migrations/0001.sql");
const SCHEMA_V2: &str = include_str!("../migrations/0002.sql");
const SCHEMA_V3: &str = include_str!("../migrations/0003.sql");
const SCHEMA_V4: &str = include_str!("../migrations/0004.sql");
const SCHEMA_V5: &str = include_str!("../migrations/0005.sql");
const SCHEMA_V6: &str = include_str!("../migrations/0006.sql");
const SCHEMA_V7: &str = include_str!("../migrations/0007.sql");
const SCHEMA_V8: &str = include_str!("../migrations/0008.sql");
const SCHEMA_V9: &str = include_str!("../migrations/0009.sql");
const SCHEMA_V10: &str = include_str!("../migrations/0010.sql");
const SCHEMA_V11: &str = include_str!("../migrations/0011.sql");
const SCHEMA_V12: &str = include_str!("../migrations/0012.sql");
const SCHEMA_V13: &str = include_str!("../migrations/0013.sql");
const SCHEMA_V14: &str = include_str!("../migrations/0014.sql");
const SCHEMA_V15: &str = include_str!("../migrations/0015.sql");
const SCHEMA_V16: &str = include_str!("../migrations/0016.sql");
const SCHEMA_V17: &str = include_str!("../migrations/0017.sql");
const SCHEMA_V18: &str = include_str!("../migrations/0018.sql");
const SCHEMA_V19: &str = include_str!("../migrations/0019.sql");
const SCHEMA_V20: &str = include_str!("../migrations/0020.sql");
const SCHEMA_V21: &str = include_str!("../migrations/0021.sql");
const SCHEMA_V22: &str = include_str!("../migrations/0022.sql");
const SCHEMA_V23: &str = include_str!("../migrations/0023.sql");
const SCHEMA_V24: &str = include_str!("../migrations/0024.sql");
const SCHEMA_V25: &str = include_str!("../migrations/0025.sql");
const SCHEMA_V26: &str = include_str!("../migrations/0026.sql");
const SCHEMA_V27: &str = include_str!("../migrations/0027.sql");
const SCHEMA_V28: &str = include_str!("../migrations/0028.sql");
const SCHEMA_VERSION: i64 = 28;
/// Default retention for audit and read-notification rows in seconds.
pub const AUDIT_RETENTION_SECONDS: i64 = 90 * 24 * 60 * 60;
/// Maximum retained notifications per user inbox.
pub const NOTIFICATION_LIMIT: i64 = 200;

/// A hosting user as stored in the panel database (without password material).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct User {
    /// Immutable user id; also the Unix uid and gid.
    pub id: i64,
    /// Immutable login and OS account name.
    pub username: String,
    /// Optional human-friendly display label.
    pub display_name: String,
    /// Optional email address (normalized lowercase; empty when unset).
    pub email: String,
    /// `root` (all users) or `user` (own account only).
    pub role: String,
    /// Disabled users cannot log in and lose their sessions.
    pub disabled: bool,
    /// Absolute path of the user's home tree.
    pub root: String,
    /// PHP version, for example `8.2`.
    pub php: String,
    /// Lifecycle state, see [`hosting::State`].
    pub state: String,
    /// Soft quota in MiB; zero means unlimited.
    pub quota_mb: u64,
    /// Inode quota; zero means unlimited.
    pub quota_inodes: u64,
    /// When the user entered `deleted`; absent in every other state.
    pub deleted_at: Option<i64>,
    /// When the user was suspended; present only in `suspended`.
    pub suspended_at: Option<i64>,
    /// Operator-supplied suspension reason while suspended.
    pub suspended_reason: String,
    /// When the user was created.
    pub created_at: i64,
    /// Assigned hosting package, if any.
    pub package_id: Option<i64>,
}

/// A hosting user to insert.
#[derive(Debug, Clone)]
pub struct NewUser {
    /// Immutable login and OS account name.
    pub username: String,
    /// Optional human-friendly display label.
    pub display_name: String,
    /// Optional email address (normalized lowercase; empty when unset).
    pub email: String,
    /// `root` or `user`.
    pub role: String,
    /// PHP version.
    pub php: String,
    /// Soft quota in MiB.
    pub quota_mb: u64,
}

/// A hostname binding and its verification state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Domain {
    /// Canonical hostname.
    pub host: String,
    /// User that owns the hostname.
    pub user_id: i64,
    /// Routing target kind: `php`, `static` or `app`.
    pub target_kind: String,
    /// Web root relative to the user's home, for example `public_html`.
    pub web_path: String,
    /// PHP version used by this domain's FPM pool (php targets).
    pub php: String,
    /// Canonical validated per-domain PHP settings JSON object.
    pub php_settings_json: String,
    /// Canonical validated per-domain PHP extension JSON array.
    pub php_extensions_json: String,
    /// Static SPA fallback to `index.html`.
    pub spa_fallback: bool,
    /// Optional app backing an `app` target.
    pub app_id: Option<i64>,
    /// Target TCP port for app/static? app reverse-proxy target.
    pub target_port: Option<u16>,
    /// Public DNS TXT token.
    pub token: String,
    /// `pending`, `verified` or `failing`; advisory only, the map trusts root.
    pub status: String,
    /// When the helper last verified the token.
    pub verified_at: Option<i64>,
    /// When the helper last attempted verification.
    pub checked_at: Option<i64>,
    /// When re-validation started failing (advisory).
    pub failed_at: Option<i64>,
    /// Per-domain TLS mode: `off`, `on` or `redirect`.
    pub tls_mode: String,
    /// Certificate source: `acme` or `custom`.
    pub tls_source: String,
    /// Certificate state: `disabled`, `pending`, `active` or `error`.
    pub tls_status: String,
    /// Certificate notAfter timestamp when active.
    pub tls_expires_at: Option<i64>,
    /// Last helper TLS check/issuance attempt.
    pub tls_checked_at: Option<i64>,
    /// Last bounded TLS error message.
    pub tls_error: String,
}

/// One long-running user application.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct App {
    /// Immutable app row id.
    pub id: i64,
    /// Owning user.
    pub user_id: i64,
    /// Unique per-user app slug.
    pub name: String,
    /// `python`, `node`, `lua`, `binary`, `custom` or `php`.
    pub runtime: String,
    /// Relative working directory under the home.
    pub working_dir: String,
    /// Command line executed directly (never through a shell).
    pub command: String,
    /// Canonical validated environment JSON object.
    pub env_json: String,
    /// Optional HTTP/WebSocket port inside the user's netns.
    pub port: Option<u16>,
    /// Start automatically with the user's slice/app lifecycle.
    pub autostart: bool,
    /// Desired running state.
    pub enabled: bool,
    /// Creation timestamp.
    pub created_at: i64,
    /// Last update timestamp.
    pub updated_at: i64,
}

/// Fields for creating or replacing an app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppFields {
    /// App slug.
    pub name: String,
    /// Runtime label.
    pub runtime: String,
    /// Relative working directory.
    pub working_dir: String,
    /// Direct command line.
    pub command: String,
    /// Canonical env JSON.
    pub env_json: String,
    /// Optional port.
    pub port: Option<u16>,
    /// Autostart flag.
    pub autostart: bool,
    /// Enabled flag.
    pub enabled: bool,
}

/// Sealed TOTP enrollment/secret record for one user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TotpRecord {
    /// Owning user id.
    pub user_id: i64,
    /// Sealed TOTP secret.
    pub sealed: secrets::SealedSecret,
    /// Whether enrollment was confirmed with a valid code.
    pub enabled: bool,
    /// Last accepted TOTP time step for replay protection.
    pub last_used_step: i64,
    /// Creation timestamp.
    pub created_at: i64,
    /// Confirmation timestamp.
    pub verified_at: Option<i64>,
}

/// One per-user notification inbox entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notification {
    /// Immutable notification id.
    pub id: i64,
    /// Owning user id.
    pub user_id: i64,
    /// Bounded category label (backup, deploy, quota, account, ...).
    pub category: String,
    /// `info`, `warning` or `error`.
    pub severity: String,
    /// Bounded human-readable message.
    pub message: String,
    /// Creation timestamp.
    pub created_at: i64,
    /// When the user marked it read.
    pub read_at: Option<i64>,
}

/// Latest helper-measured systemd status for one app worker.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AppStatus {
    /// Owning app id.
    pub app_id: i64,
    /// systemd ActiveState (for example `active`, `failed`, `inactive`).
    pub state: String,
    /// systemd SubState (for example `running`, `dead`, `auto-restart`).
    pub sub_state: String,
    /// Main process id (`0` when inactive).
    pub pid: u32,
    /// systemd restart counter.
    pub restarts: u32,
    /// systemd Result value.
    pub result: String,
    /// Last process exit status.
    pub exit_code: i32,
    /// Current memory usage in bytes.
    pub memory_bytes: u64,
    /// Current task count.
    pub tasks: u64,
    /// Bounded failure summary when unhealthy.
    pub last_error: String,
    /// Bounded tail of the app log captured by the helper.
    pub log_tail: String,
    /// When the helper recorded this sample.
    pub updated_at: i64,
}

/// One Composer deployment job for a PHP app worker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppDeployment {
    /// Immutable deployment id.
    pub id: i64,
    /// Owning app id.
    pub app_id: i64,
    /// Owning user id.
    pub user_id: i64,
    /// `pending`, `running`, `completed` or `failed`.
    pub status: String,
    /// Current helper stage.
    pub stage: String,
    /// Bounded error detail.
    pub error: String,
    /// Bounded Composer output tail.
    pub output: String,
    /// When the deployment was queued.
    pub requested_at: i64,
    /// When the helper started it.
    pub started_at: Option<i64>,
    /// When it completed or failed.
    pub finished_at: Option<i64>,
}

/// One optional sub-path route mounted on a verified domain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DomainPathRoute {
    /// Immutable route id.
    pub id: i64,
    /// Owning domain host.
    pub domain_host: String,
    /// Normalized path prefix such as `/api/`.
    pub path_prefix: String,
    /// `app` or `static`.
    pub target_kind: String,
    /// Optional app backing an `app` route.
    pub app_id: Option<i64>,
    /// Target port for an `app` route.
    pub target_port: Option<u16>,
    /// Relative static directory for a `static` route.
    pub web_path: String,
    /// Creation timestamp.
    pub created_at: i64,
    /// Last update timestamp.
    pub updated_at: i64,
}

/// One user-owned MariaDB database.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserDatabase {
    /// Immutable database row id.
    pub id: i64,
    /// Owning user.
    pub user_id: i64,
    /// Custom MariaDB database name.
    pub name: String,
    /// `active` or `deleting` (waiting for the helper to drop it).
    pub state: String,
    /// When the database was requested.
    pub created_at: i64,
    /// Whether the optional per-database password account is enabled.
    pub password_user: bool,
    /// Current secret version; zero when no password account exists.
    pub password_version: u32,
    /// When the password was last generated or rotated.
    pub password_rotated_at: Option<i64>,
}

/// Sealed password secret and its metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatabaseSecret {
    /// Encrypted password material.
    pub sealed: secrets::SealedSecret,
    /// Version incremented on rotation.
    pub version: u32,
    /// When the password account secret was created.
    pub created_at: i64,
    /// When the password was last rotated.
    pub rotated_at: i64,
}

/// One recorded database backup metadata row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatabaseBackup {
    /// Immutable backup metadata id.
    pub id: i64,
    /// Database the backup belongs to.
    pub database_id: i64,
    /// Owning user.
    pub user_id: i64,
    /// Human label.
    pub label: String,
    /// Backup size in bytes.
    pub size_bytes: u64,
    /// SHA-256 checksum when known, otherwise empty.
    pub checksum_sha256: String,
    /// `recorded`, `verified` or `failed`.
    pub status: String,
    /// When the metadata row was recorded.
    pub created_at: i64,
    /// When the recorded backup completed.
    pub completed_at: Option<i64>,
}

/// Latest measured resource usage for one user.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UserUsage {
    /// Owning user id.
    pub user_id: i64,
    /// Allocated bytes in the user's home tree.
    pub disk_bytes: u64,
    /// Total MariaDB database bytes for active user databases.
    pub database_bytes: u64,
    /// Whether database write privileges are currently restricted by quota.
    pub database_over_quota: bool,
    /// Slice CPU usage in microseconds.
    pub cpu_usage_usec: u64,
    /// Current slice memory in bytes.
    pub memory_bytes: u64,
    /// Current slice task count.
    pub tasks: u64,
    /// Slice block IO read bytes.
    pub io_read_bytes: u64,
    /// Slice block IO write bytes.
    pub io_write_bytes: u64,
    /// Bytes used by app logs under `app_log_dir/<username>`.
    pub app_log_bytes: u64,
    /// Bytes used by cron logs under `<home>/logs/cron`.
    pub cron_log_bytes: u64,
    /// When the snapshot was recorded.
    pub updated_at: i64,
}

/// One full-account backup or restore/import job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountBackup {
    /// Immutable job id.
    pub id: i64,
    /// Owning user.
    pub user_id: i64,
    /// `backup` or `restore`.
    pub operation: String,
    /// `pending`, `running`, `completed` or `failed`.
    pub status: String,
    /// Relative archive path under the user home (destination for backups,
    /// source for restore/import).
    pub archive_path: String,
    /// Root-owned off-host copy path when offsite storage is configured.
    pub offsite_path: String,
    /// Archive size in bytes when known.
    pub size_bytes: u64,
    /// Archive SHA-256 checksum when known.
    pub checksum_sha256: String,
    /// Current helper stage.
    pub stage: String,
    /// Helper progress percentage.
    pub progress: u32,
    /// Bounded error detail from the helper.
    pub error: String,
    /// When the job was requested.
    pub created_at: i64,
    /// When the helper started the job.
    pub started_at: Option<i64>,
    /// When the job finished or failed.
    pub finished_at: Option<i64>,
}

/// One admin-only rename maintenance job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenameJob {
    /// Immutable job id.
    pub id: i64,
    /// User being renamed.
    pub user_id: i64,
    /// Username before the rename.
    pub old_username: String,
    /// Requested new username.
    pub new_username: String,
    /// `pending`, `running`, `completed` or `failed`.
    pub status: String,
    /// Progress marker used by the root helper for resume/rollback.
    pub stage: String,
    /// Root-only backup directory created by the helper.
    pub backup_dir: String,
    /// Failure detail when the job failed/rolled back.
    pub error: String,
    /// When the admin requested the rename.
    pub created_at: i64,
    /// When the job was last updated.
    pub updated_at: i64,
    /// When the job finished or rolled back.
    pub completed_at: Option<i64>,
}

/// One control-plane update job requested through the local CLI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateJob {
    /// Immutable job id.
    pub id: i64,
    /// Requested signed release version (`X.Y.Z`).
    pub target_version: String,
    /// `pending`, `running`, `completed` or `failed`.
    pub status: String,
    /// Progress marker updated by the updater.
    pub stage: String,
    /// Recorded progress percentage (0-100).
    pub percent: i64,
    /// Root-only backup directory retained by the updater.
    pub backup_dir: String,
    /// Failure detail when the job failed/rolled back.
    pub error: String,
    /// When the local operator queued the job.
    pub requested_at: i64,
    /// When the helper claimed the job.
    pub started_at: Option<i64>,
    /// When the job finished or failed.
    pub finished_at: Option<i64>,
}

/// One bounded terminal-style log line recorded for an update job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateJobLog {
    /// Immutable log row id.
    pub id: i64,
    /// Owning update job id.
    pub job_id: i64,
    /// When the line was recorded.
    pub ts: i64,
    /// Update stage active when the line was recorded.
    pub stage: String,
    /// Bounded single-line message.
    pub message: String,
}

/// Helper-backed latest-version check state for the root dashboard.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UpdateCheck {
    /// `idle`, `pending`, `running`, `completed` or `failed`.
    pub status: String,
    /// Last successfully resolved published release version (`X.Y.Z`).
    pub latest_version: String,
    /// Failure detail from the most recent failed check.
    pub error: String,
    /// When the panel requested the latest check.
    pub requested_at: Option<i64>,
    /// When the helper claimed the check.
    pub started_at: Option<i64>,
    /// When the check attempt finished or failed.
    pub finished_at: Option<i64>,
    /// When the latest version was last successfully confirmed.
    pub checked_at: Option<i64>,
}

/// Incremental cursor for the nginx bandwidth access log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BandwidthCursor {
    /// Log path stored with the cursor.
    pub path: String,
    /// File device id.
    pub dev: i64,
    /// File inode.
    pub inode: i64,
    /// Byte offset of the next unprocessed line.
    pub offset: i64,
}

/// One user's monthly bandwidth usage plus policy state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BandwidthRecord {
    /// User id.
    pub user_id: i64,
    /// Bytes attributed in the requested UTC month.
    pub bytes: u64,
    /// When the HTTP-only over-limit marker was set, if any.
    pub limited_at: Option<i64>,
    /// Month in which the warning audit edge was last recorded.
    pub warned_period: Option<String>,
}

/// One scoped API token (metadata only; the secret is never stored).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiToken {
    /// Immutable token row id.
    pub id: i64,
    /// Owning panel user.
    pub user_id: i64,
    /// Human label unique per user.
    pub name: String,
    /// Canonical capability scopes.
    pub scopes: Vec<String>,
    /// When the token was created.
    pub created_at: i64,
    /// Optional expiry timestamp.
    pub expires_at: Option<i64>,
    /// Last successful use timestamp.
    pub last_used_at: Option<i64>,
}

/// Persistent helper-run observability state.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HelperState {
    /// Start timestamp of the latest helper invocation.
    pub last_started_at: Option<i64>,
    /// Finish timestamp of the latest helper invocation.
    pub last_finished_at: Option<i64>,
    /// Finish timestamp of the latest successful invocation.
    pub last_success_at: Option<i64>,
    /// Latest failure detail (bounded, never secrets).
    pub last_error: String,
    /// Consecutive failed invocations.
    pub consecutive_failures: i64,
    /// Total invocations.
    pub total_runs: i64,
    /// Total failed invocations.
    pub total_failures: i64,
}

/// Bounded capacity counters derived from existing panel state.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CapacityCounts {
    /// Stored per-user usage snapshots.
    pub usage_snapshots: u64,
    /// Total configured app workers.
    pub apps_total: u64,
    /// Enabled app workers.
    pub apps_enabled: u64,
    /// Pending or running Composer deployment jobs.
    pub app_deployments_active: u64,
    /// Pending or running account backup/restore jobs.
    pub account_backups_active: u64,
}

/// One immutable audit record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditEntry {
    /// Row id.
    pub id: i64,
    /// Unix timestamp.
    pub ts: i64,
    /// Acting panel user id, if any.
    pub user_id: Option<i64>,
    /// Target hosting user id, if any.
    pub target_user_id: Option<i64>,
    /// Stable action name.
    pub action: String,
    /// Human-readable detail (never secrets).
    pub detail: String,
}

/// One user SSH public key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserKey {
    /// Immutable key id.
    pub id: i64,
    /// User that owns the key.
    pub user_id: i64,
    /// Changeable label, unique per user.
    pub name: String,
    /// Canonical OpenSSH public-key line.
    pub public_key: String,
    /// `SHA256:<base64>` fingerprint.
    pub fingerprint: String,
    /// When the key was added.
    pub created_at: i64,
}

/// One user cron job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CronJob {
    /// Immutable job id.
    pub id: i64,
    /// User that owns the job.
    pub user_id: i64,
    /// Canonical five-field cron schedule.
    pub schedule: String,
    /// Shell command, run as the user by cron.
    pub command: String,
    /// Disabled jobs are retained in SQLite but not written to the crontab.
    pub enabled: bool,
    /// Wall-clock timeout in seconds; zero disables the timeout.
    pub timeout_seconds: u32,
    /// Virtual-memory limit in MiB; zero disables the limit.
    pub memory_mb: u32,
    /// When the job was created.
    pub created_at: i64,
    /// When the job was last changed.
    pub updated_at: i64,
}

/// Store error.
#[derive(Debug)]
pub enum StoreError {
    /// SQLite reported an error.
    Sqlite(rusqlite::Error),
    /// No id is available in the configured range.
    IdExhausted,
    /// The username is already taken.
    DuplicateUsername(String),
    /// The hostname is already bound to a user.
    DuplicateDomain(String),
    /// The database name is already taken.
    DuplicateDatabaseName(String),
    /// The key name is already used by this user.
    DuplicateKeyName(String),
    /// The public key is already installed for this user.
    DuplicateKey(String),
    /// The user does not exist.
    NotFound(i64),
    /// The user's home path could not be represented as UTF-8.
    InvalidRoot,
    /// The database was written by a newer binary.
    NewerSchema(i64),
    /// A rename maintenance job is already pending or running for this user.
    RenamePending(i64),
    /// A rename maintenance job conflicts with current state.
    RenameConflict,
    /// An update job is already pending or running.
    UpdateJobActive,
    /// An update check is already pending or running.
    UpdateCheckActive,
    /// The package name is already taken.
    DuplicatePackageName(String),
    /// The package is assigned to users and cannot be deleted.
    PackageInUse(i64),
    /// The API token name is already used by this user.
    DuplicateTokenName(String),
    /// The app name is already used by this user.
    DuplicateAppName(String),
    /// A sub-path route already exists for this domain/prefix.
    DuplicateDomainRoute(String),
    /// The app id does not exist for this user.
    MissingApp(i64),
    /// An account backup/restore job is already pending or running for this user.
    BackupJobActive(i64),
    /// A Composer deployment is already pending or running for this app.
    AppDeployActive(i64),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Sqlite(e) => write!(f, "store: {e}"),
            Self::IdExhausted => write!(f, "store: no free user id in the configured range"),
            Self::DuplicateUsername(name) => write!(f, "store: username `{name}` already exists"),
            Self::DuplicateDomain(host) => write!(f, "store: domain `{host}` already exists"),
            Self::DuplicateDatabaseName(name) => {
                write!(f, "store: database `{name}` already exists")
            }
            Self::DuplicateKeyName(name) => write!(f, "store: key name `{name}` already exists"),
            Self::DuplicateKey(fingerprint) => {
                write!(f, "store: key {fingerprint} is already installed")
            }
            Self::NotFound(id) => write!(f, "store: user {id} does not exist"),
            Self::InvalidRoot => write!(f, "store: user home is not valid UTF-8"),
            Self::NewerSchema(v) => {
                write!(f, "store: database schema {v} is newer than this binary")
            }
            Self::RenamePending(id) => {
                write!(f, "store: user {id} already has an active rename job")
            }
            Self::RenameConflict => write!(f, "store: rename state conflicts with current state"),
            Self::UpdateJobActive => write!(f, "store: an update job is already active"),
            Self::UpdateCheckActive => write!(f, "store: an update check is already active"),
            Self::DuplicatePackageName(name) => {
                write!(f, "store: package `{name}` already exists")
            }
            Self::PackageInUse(id) => write!(f, "store: package {id} is assigned to users"),
            Self::DuplicateTokenName(name) => {
                write!(f, "store: API token `{name}` already exists")
            }
            Self::DuplicateAppName(name) => write!(f, "store: app `{name}` already exists"),
            Self::DuplicateDomainRoute(prefix) => {
                write!(f, "store: route `{prefix}` already exists on this domain")
            }
            Self::MissingApp(id) => write!(f, "store: app {id} does not exist"),
            Self::BackupJobActive(id) => {
                write!(
                    f,
                    "store: user {id} already has an active backup or restore job"
                )
            }
            Self::AppDeployActive(id) => {
                write!(f, "store: app {id} already has an active deployment")
            }
        }
    }
}

impl std::error::Error for StoreError {}

impl From<rusqlite::Error> for StoreError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Sqlite(error)
    }
}

/// Open panel state.
pub struct Store {
    pub(crate) conn: Connection,
}

impl Store {
    /// Open or create the database.
    pub fn open(path: &Path) -> Result<Self, StoreError> {
        let conn = Connection::open(path)?;
        let _mode: String = conn.query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.pragma_update(None, "busy_timeout", 5_000i64)?;
        Ok(Self { conn })
    }

    /// Apply the schema if needed and return the resulting version.
    #[allow(clippy::cognitive_complexity)]
    pub fn migrate(&mut self) -> Result<i64, StoreError> {
        let mut version = self.schema_version()?;
        if version > SCHEMA_VERSION {
            return Err(StoreError::NewerSchema(version));
        }
        if version == 0 {
            // New databases start directly at the current consolidated schema.
            self.conn.execute_batch(SCHEMA_V9)?;
            self.conn.execute_batch(SCHEMA_V10)?;
            self.conn.execute_batch(SCHEMA_V11)?;
            self.conn.execute_batch(SCHEMA_V12)?;
            self.conn.execute_batch(SCHEMA_V13)?;
            self.conn.execute_batch(SCHEMA_V14)?;
            self.conn.execute_batch(SCHEMA_V15)?;
            self.conn.execute_batch(SCHEMA_V16)?;
            self.conn.execute_batch(SCHEMA_V17)?;
            self.conn.execute_batch(SCHEMA_V18)?;
            self.conn.execute_batch(SCHEMA_V19)?;
            self.conn.execute_batch(SCHEMA_V20)?;
            self.conn.execute_batch(SCHEMA_V21)?;
            self.conn.execute_batch(SCHEMA_V22)?;
            self.conn.execute_batch(SCHEMA_V23)?;
            self.conn.execute_batch(SCHEMA_V24)?;
            self.conn.execute_batch(SCHEMA_V25)?;
            self.conn.execute_batch(SCHEMA_V26)?;
            self.conn.execute_batch(SCHEMA_V27)?;
            self.conn.execute_batch(SCHEMA_V28)?;
            return self.schema_version();
        }
        if version == 1 {
            self.conn.execute_batch(SCHEMA_V2)?;
            version = 2;
        }
        if version == 2 {
            self.conn.execute_batch(SCHEMA_V3)?;
            version = 3;
        }
        if version == 3 {
            self.conn.execute_batch(SCHEMA_V4)?;
            version = 4;
        }
        if version == 4 {
            self.conn.execute_batch(SCHEMA_V5)?;
            version = 5;
        }
        if version == 5 {
            self.conn.execute_batch(SCHEMA_V6)?;
            version = 6;
        }
        if version == 6 {
            self.conn.execute_batch(SCHEMA_V7)?;
            version = 7;
        }
        if version == 7 {
            self.conn.execute_batch(SCHEMA_V8)?;
            version = 8;
        }
        if version == 8 {
            self.conn.execute_batch(SCHEMA_V9)?;
            version = 9;
        }
        if version == 9 {
            self.conn.execute_batch(SCHEMA_V10)?;
            version = 10;
        }
        if version == 10 {
            self.conn.execute_batch(SCHEMA_V11)?;
            version = 11;
        }
        if version == 11 {
            self.conn.execute_batch(SCHEMA_V12)?;
            version = 12;
        }
        if version == 12 {
            self.conn.execute_batch(SCHEMA_V13)?;
            version = 13;
        }
        if version == 13 {
            self.conn.execute_batch(SCHEMA_V14)?;
            version = 14;
        }
        if version == 14 {
            self.conn.execute_batch(SCHEMA_V15)?;
            version = 15;
        }
        if version == 15 {
            self.conn.execute_batch(SCHEMA_V16)?;
            version = 16;
        }
        if version == 16 {
            self.conn.execute_batch(SCHEMA_V17)?;
            version = 17;
        }
        if version == 17 {
            self.conn.execute_batch(SCHEMA_V18)?;
            version = 18;
        }
        if version == 18 {
            self.conn.execute_batch(SCHEMA_V19)?;
            version = 19;
        }
        if version == 19 {
            self.conn.execute_batch(SCHEMA_V20)?;
            version = 20;
        }
        if version == 20 {
            self.conn.execute_batch(SCHEMA_V21)?;
            version = 21;
        }
        if version == 21 {
            self.conn.execute_batch(SCHEMA_V22)?;
            version = 22;
        }
        if version == 22 {
            self.conn.execute_batch(SCHEMA_V23)?;
            version = 23;
        }
        if version == 23 {
            self.conn.execute_batch(SCHEMA_V24)?;
            version = 24;
        }
        if version == 24 {
            self.conn.execute_batch(SCHEMA_V25)?;
            version = 25;
        }
        if version == 25 {
            self.conn.execute_batch(SCHEMA_V26)?;
            version = 26;
        }
        if version == 26 {
            self.conn.execute_batch(SCHEMA_V27)?;
            version = 27;
        }
        if version == 27 {
            self.conn.execute_batch(SCHEMA_V28)?;
        }
        self.schema_version()
    }

    /// Current schema version reported by SQLite.
    pub fn schema_version(&self) -> Result<i64, StoreError> {
        Ok(self
            .conn
            .pragma_query_value(None, "user_version", |row| row.get(0))?)
    }

    /// Insert a user, allocating the next immutable id in the hosting range.
    pub fn add_user(
        &mut self,
        new: &NewUser,
        password_hash: &str,
        now: i64,
        id_floor: i64,
        user_root: &Path,
    ) -> Result<User, StoreError> {
        let tx = self.conn.transaction()?;
        let stored: String =
            tx.query_row("SELECT value FROM meta WHERE key = 'next_id'", [], |row| {
                row.get(0)
            })?;
        let next: i64 = stored.parse().unwrap_or(hosting::ID_MIN);
        let id = next.max(id_floor);
        hosting::validate_id(id).map_err(|_| StoreError::IdExhausted)?;
        let root = crate::names::home(user_root, &new.username)
            .to_str()
            .ok_or(StoreError::InvalidRoot)?
            .to_string();
        tx.execute(
            "UPDATE meta SET value = ?1 WHERE key = 'next_id'",
            params![(id + 1).to_string()],
        )?;
        let inserted = tx.execute(
            "INSERT INTO users
                 (id, username, display_name, email, password_hash, role, disabled, root,
                  php, state, quota_mb, quota_inodes, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, ?7, ?8, 'stopped', ?9, 0, ?10, ?10)",
            params![
                id,
                new.username,
                new.display_name,
                new.email,
                password_hash,
                new.role,
                root,
                new.php,
                new.quota_mb as i64,
                now
            ],
        );
        match inserted {
            Ok(_) => {}
            Err(rusqlite::Error::SqliteFailure(error, _))
                if error.code == ErrorCode::ConstraintViolation =>
            {
                return Err(StoreError::DuplicateUsername(new.username.clone()));
            }
            Err(error) => return Err(error.into()),
        }
        tx.commit()?;
        self.user(id)?.ok_or(StoreError::NotFound(id))
    }

    /// Look up one hosting user by id.
    pub fn user(&self, id: i64) -> Result<Option<User>, StoreError> {
        let user = self
            .conn
            .query_row(
                "SELECT id, username, display_name, email, role, disabled, root, php,
                        state, quota_mb, quota_inodes, deleted_at, created_at,
                        package_id, suspended_at, suspended_reason
                   FROM users WHERE id = ?1",
                params![id],
                row_to_user,
            )
            .optional()?;
        Ok(user)
    }

    /// Look up one hosting user by login name (without password material).
    pub fn user_by_login(&self, username: &str) -> Result<Option<User>, StoreError> {
        let user = self
            .conn
            .query_row(
                "SELECT id, username, display_name, email, role, disabled, root, php,
                        state, quota_mb, quota_inodes, deleted_at, created_at,
                        package_id, suspended_at, suspended_reason
                   FROM users WHERE username = ?1",
                params![username],
                row_to_user,
            )
            .optional()?;
        Ok(user)
    }

    /// List all hosting users ordered by id.
    pub fn users(&self) -> Result<Vec<User>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT id, username, display_name, email, role, disabled, root, php, state,
                    quota_mb, quota_inodes, deleted_at, created_at, package_id,
                    suspended_at, suspended_reason
               FROM users ORDER BY username",
        )?;
        let rows = statement.query_map([], row_to_user)?;
        let mut users = Vec::new();
        for row in rows {
            users.push(row?);
        }
        Ok(users)
    }

    /// List all packages ordered by name.
    pub fn packages(&self) -> Result<Vec<Package>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT id, name, quota_mb, quota_inodes, bandwidth_mb,
                    cpu_quota_percent, memory_limit_mb, io_weight, max_processes,
                    bandwidth_rate_kbps, max_domains, max_databases, max_ssh_keys,
                    max_cron_jobs, sftp_enabled, webdav_enabled, ssh_shell_enabled,
                    php_enabled, php_mode, max_apps, cron_enabled, default_php,
                    created_at, updated_at
               FROM packages ORDER BY name",
        )?;
        let rows = statement.query_map([], row_to_package)?;
        let mut packages = Vec::new();
        for row in rows {
            packages.push(row?);
        }
        Ok(packages)
    }

    /// Look up one package by id.
    pub fn package_by_id(&self, id: i64) -> Result<Option<Package>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, name, quota_mb, quota_inodes, bandwidth_mb,
                    cpu_quota_percent, memory_limit_mb, io_weight, max_processes,
                    bandwidth_rate_kbps, max_domains, max_databases, max_ssh_keys,
                    max_cron_jobs, sftp_enabled, webdav_enabled, ssh_shell_enabled,
                    php_enabled, php_mode, max_apps, cron_enabled, default_php,
                    created_at, updated_at
               FROM packages WHERE id = ?1",
                params![id],
                row_to_package,
            )
            .optional()?)
    }

    /// Look up one package by name.
    pub fn package_by_name(&self, name: &str) -> Result<Option<Package>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, name, quota_mb, quota_inodes, bandwidth_mb,
                    cpu_quota_percent, memory_limit_mb, io_weight, max_processes,
                    bandwidth_rate_kbps, max_domains, max_databases, max_ssh_keys,
                    max_cron_jobs, sftp_enabled, webdav_enabled, ssh_shell_enabled,
                    php_enabled, php_mode, max_apps, cron_enabled, default_php,
                    created_at, updated_at
               FROM packages WHERE name = ?1",
                params![name],
                row_to_package,
            )
            .optional()?)
    }

    /// Create a package.
    pub fn add_package(&mut self, fields: &PackageFields, now: i64) -> Result<Package, StoreError> {
        let inserted = self.conn.execute(
            "INSERT INTO packages
                 (name, quota_mb, quota_inodes, bandwidth_mb,
                  cpu_quota_percent, memory_limit_mb, io_weight, max_processes,
                  bandwidth_rate_kbps, max_domains, max_databases, max_ssh_keys,
                  max_cron_jobs, sftp_enabled, webdav_enabled, ssh_shell_enabled,
                  php_enabled, php_mode, max_apps, cron_enabled, default_php,
                  created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13,
                     ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?22)",
            params![
                fields.name,
                fields.quota_mb as i64,
                fields.quota_inodes as i64,
                fields.bandwidth_mb as i64,
                i64::from(fields.cpu_quota_percent),
                fields.memory_limit_mb as i64,
                i64::from(fields.io_weight),
                i64::from(fields.max_processes),
                i64::from(fields.bandwidth_rate_kbps),
                i64::from(fields.max_domains),
                i64::from(fields.max_databases),
                i64::from(fields.max_ssh_keys),
                i64::from(fields.max_cron_jobs),
                fields.sftp_enabled as i64,
                fields.webdav_enabled as i64,
                fields.ssh_shell_enabled as i64,
                fields.php_enabled as i64,
                fields.php_mode,
                i64::from(fields.max_apps),
                fields.cron_enabled as i64,
                fields.default_php,
                now
            ],
        );
        match inserted {
            Ok(_) => {}
            Err(rusqlite::Error::SqliteFailure(error, _))
                if error.code == ErrorCode::ConstraintViolation =>
            {
                return Err(StoreError::DuplicatePackageName(fields.name.clone()));
            }
            Err(error) => return Err(error.into()),
        }
        let id = self.conn.last_insert_rowid();
        self.package_by_id(id)?.ok_or(StoreError::NotFound(id))
    }

    /// Replace a package definition.
    pub fn update_package(
        &mut self,
        id: i64,
        fields: &PackageFields,
        now: i64,
    ) -> Result<Option<Package>, StoreError> {
        let updated = self.conn.execute(
            "UPDATE packages
                SET name = ?1, quota_mb = ?2, quota_inodes = ?3,
                    bandwidth_mb = ?4, cpu_quota_percent = ?5,
                    memory_limit_mb = ?6, io_weight = ?7, max_processes = ?8,
                    bandwidth_rate_kbps = ?9, max_domains = ?10, max_databases = ?11,
                    max_ssh_keys = ?12, max_cron_jobs = ?13, sftp_enabled = ?14,
                    webdav_enabled = ?15, ssh_shell_enabled = ?16,
                    php_enabled = ?17, php_mode = ?18, max_apps = ?19,
                    cron_enabled = ?20, default_php = ?21, updated_at = ?22
              WHERE id = ?23",
            params![
                fields.name,
                fields.quota_mb as i64,
                fields.quota_inodes as i64,
                fields.bandwidth_mb as i64,
                i64::from(fields.cpu_quota_percent),
                fields.memory_limit_mb as i64,
                i64::from(fields.io_weight),
                i64::from(fields.max_processes),
                i64::from(fields.bandwidth_rate_kbps),
                i64::from(fields.max_domains),
                i64::from(fields.max_databases),
                i64::from(fields.max_ssh_keys),
                i64::from(fields.max_cron_jobs),
                fields.sftp_enabled as i64,
                fields.webdav_enabled as i64,
                fields.ssh_shell_enabled as i64,
                fields.php_enabled as i64,
                fields.php_mode,
                i64::from(fields.max_apps),
                fields.cron_enabled as i64,
                fields.default_php,
                now,
                id
            ],
        );
        match updated {
            Ok(0) => return Ok(None),
            Ok(_) => {}
            Err(rusqlite::Error::SqliteFailure(error, _))
                if error.code == ErrorCode::ConstraintViolation =>
            {
                return Err(StoreError::DuplicatePackageName(fields.name.clone()));
            }
            Err(error) => return Err(error.into()),
        }
        self.package_by_id(id)
    }

    /// Delete a package that is not assigned to any user.
    pub fn remove_package(&mut self, id: i64) -> Result<bool, StoreError> {
        let assigned: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM users WHERE package_id = ?1",
            params![id],
            |row| row.get(0),
        )?;
        if assigned > 0 {
            return Err(StoreError::PackageInUse(id));
        }
        let changed = self
            .conn
            .execute("DELETE FROM packages WHERE id = ?1", params![id])?;
        Ok(changed == 1)
    }

    /// Read explicit per-user overrides (empty when none are stored).
    pub fn user_overrides(&self, user_id: i64) -> Result<UserOverrides, StoreError> {
        let row = self
            .conn
            .query_row(
                "SELECT quota_mb, quota_inodes, bandwidth_mb,
                        cpu_quota_percent, memory_limit_mb, io_weight,
                        max_processes, bandwidth_rate_kbps, max_domains,
                        max_databases, max_ssh_keys, max_cron_jobs, php,
                        sftp_enabled, webdav_enabled, ssh_shell_enabled,
                        php_enabled, php_mode, max_apps, cron_enabled
                   FROM user_overrides WHERE user_id = ?1",
                params![user_id],
                |row| {
                    Ok(UserOverrides {
                        quota_mb: row.get::<_, Option<i64>>(0)?.map(|v| v as u64),
                        quota_inodes: row.get::<_, Option<i64>>(1)?.map(|v| v as u64),
                        bandwidth_mb: row.get::<_, Option<i64>>(2)?.map(|v| v as u64),
                        cpu_quota_percent: row.get::<_, Option<i64>>(3)?.map(|v| v as u32),
                        memory_limit_mb: row.get::<_, Option<i64>>(4)?.map(|v| v as u64),
                        io_weight: row.get::<_, Option<i64>>(5)?.map(|v| v as u32),
                        max_processes: row.get::<_, Option<i64>>(6)?.map(|v| v as u32),
                        bandwidth_rate_kbps: row.get::<_, Option<i64>>(7)?.map(|v| v as u32),
                        max_domains: row.get::<_, Option<i64>>(8)?.map(|v| v as u32),
                        max_databases: row.get::<_, Option<i64>>(9)?.map(|v| v as u32),
                        max_ssh_keys: row.get::<_, Option<i64>>(10)?.map(|v| v as u32),
                        max_cron_jobs: row.get::<_, Option<i64>>(11)?.map(|v| v as u32),
                        php: row.get(12)?,
                        sftp_enabled: row.get::<_, Option<i64>>(13)?.map(|v| v != 0),
                        webdav_enabled: row.get::<_, Option<i64>>(14)?.map(|v| v != 0),
                        ssh_shell_enabled: row.get::<_, Option<i64>>(15)?.map(|v| v != 0),
                        php_enabled: row.get::<_, Option<i64>>(16)?.map(|v| v != 0),
                        php_mode: row.get(17)?,
                        max_apps: row.get::<_, Option<i64>>(18)?.map(|v| v as u32),
                        cron_enabled: row.get::<_, Option<i64>>(19)?.map(|v| v != 0),
                    })
                },
            )
            .optional()?;
        Ok(row.unwrap_or_default())
    }

    /// Store package assignment, effective quota/inodes/PHP and overrides.
    #[allow(clippy::too_many_arguments)]
    pub fn set_user_limits(
        &mut self,
        user_id: i64,
        package_id: Option<i64>,
        quota_mb: u64,
        quota_inodes: u64,
        php: &str,
        overrides: &UserOverrides,
        now: i64,
    ) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        let changed = tx.execute(
            "UPDATE users
                SET package_id = ?1, quota_mb = ?2, quota_inodes = ?3, php = ?4,
                    updated_at = ?5
              WHERE id = ?6",
            params![
                package_id,
                quota_mb as i64,
                quota_inodes as i64,
                php,
                now,
                user_id
            ],
        )?;
        if changed == 0 {
            return Err(StoreError::NotFound(user_id));
        }
        if overrides.is_empty() {
            tx.execute(
                "DELETE FROM user_overrides WHERE user_id = ?1",
                params![user_id],
            )?;
        } else {
            tx.execute(
                "INSERT INTO user_overrides
                     (user_id, quota_mb, quota_inodes, bandwidth_mb,
                      cpu_quota_percent, memory_limit_mb, io_weight,
                      max_processes, bandwidth_rate_kbps, max_domains,
                      max_databases, max_ssh_keys, max_cron_jobs, php,
                      sftp_enabled, webdav_enabled, ssh_shell_enabled,
                      php_enabled, php_mode, max_apps, cron_enabled)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12,
                         ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21)
                 ON CONFLICT(user_id) DO UPDATE SET
                     quota_mb = excluded.quota_mb,
                     quota_inodes = excluded.quota_inodes,
                     bandwidth_mb = excluded.bandwidth_mb,
                     cpu_quota_percent = excluded.cpu_quota_percent,
                     memory_limit_mb = excluded.memory_limit_mb,
                     io_weight = excluded.io_weight,
                     max_processes = excluded.max_processes,
                     bandwidth_rate_kbps = excluded.bandwidth_rate_kbps,
                     max_domains = excluded.max_domains,
                     max_databases = excluded.max_databases,
                     max_ssh_keys = excluded.max_ssh_keys,
                     max_cron_jobs = excluded.max_cron_jobs,
                     php = excluded.php,
                     sftp_enabled = excluded.sftp_enabled,
                     webdav_enabled = excluded.webdav_enabled,
                     ssh_shell_enabled = excluded.ssh_shell_enabled,
                     php_enabled = excluded.php_enabled,
                     php_mode = excluded.php_mode,
                     max_apps = excluded.max_apps,
                     cron_enabled = excluded.cron_enabled",
                params![
                    user_id,
                    overrides.quota_mb.map(|v| v as i64),
                    overrides.quota_inodes.map(|v| v as i64),
                    overrides.bandwidth_mb.map(|v| v as i64),
                    overrides.cpu_quota_percent.map(i64::from),
                    overrides.memory_limit_mb.map(|v| v as i64),
                    overrides.io_weight.map(i64::from),
                    overrides.max_processes.map(i64::from),
                    overrides.bandwidth_rate_kbps.map(i64::from),
                    overrides.max_domains.map(i64::from),
                    overrides.max_databases.map(i64::from),
                    overrides.max_ssh_keys.map(i64::from),
                    overrides.max_cron_jobs.map(i64::from),
                    overrides.php,
                    overrides.sftp_enabled.map(i64::from),
                    overrides.webdav_enabled.map(i64::from),
                    overrides.ssh_shell_enabled.map(i64::from),
                    overrides.php_enabled.map(i64::from),
                    overrides.php_mode,
                    overrides.max_apps.map(i64::from),
                    overrides.cron_enabled.map(i64::from),
                ],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Update the optional human-friendly display name.
    pub fn set_display_name(
        &mut self,
        username: &str,
        display_name: &str,
        now: i64,
    ) -> Result<(), StoreError> {
        let changed = self.conn.execute(
            "UPDATE users SET display_name = ?1, updated_at = ?2 WHERE username = ?3",
            params![display_name, now, username],
        )?;
        if changed == 0 {
            return Err(StoreError::NotFound(0));
        }
        Ok(())
    }

    /// Update the optional normalized email address.
    pub fn set_email(&mut self, username: &str, email: &str, now: i64) -> Result<(), StoreError> {
        let changed = self.conn.execute(
            "UPDATE users SET email = ?1, updated_at = ?2 WHERE username = ?3",
            params![email, now, username],
        )?;
        if changed == 0 {
            return Err(StoreError::NotFound(0));
        }
        Ok(())
    }

    /// Change a user's lifecycle state.
    pub fn set_state(
        &mut self,
        id: i64,
        state: hosting::State,
        now: i64,
    ) -> Result<(), StoreError> {
        let changed = self.conn.execute(
            "UPDATE users
                SET state = ?1,
                    deleted_at = CASE WHEN ?1 = 'deleted' THEN ?2 ELSE NULL END,
                    suspended_at = CASE WHEN ?1 = 'suspended'
                                        THEN COALESCE(suspended_at, ?2) ELSE NULL END,
                    suspended_reason = CASE WHEN ?1 = 'suspended'
                                            THEN suspended_reason ELSE '' END,
                    updated_at = ?2
              WHERE id = ?3",
            params![state.as_str(), now, id],
        )?;
        if changed == 0 {
            return Err(StoreError::NotFound(id));
        }
        Ok(())
    }

    /// Enter the `suspended` state with an operator reason.
    pub fn suspend_user(
        &mut self,
        id: i64,
        reason: &str,
        now: i64,
    ) -> Result<Option<User>, StoreError> {
        let changed = self.conn.execute(
            "UPDATE users
                SET state = 'suspended', deleted_at = NULL,
                    suspended_at = COALESCE(suspended_at, ?1),
                    suspended_reason = ?2, updated_at = ?1
              WHERE id = ?3 AND state NOT IN ('deleted', 'deleting')",
            params![now, reason, id],
        )?;
        if changed != 1 {
            return Ok(None);
        }
        self.user(id)
    }

    /// Leave the `suspended` state into `stopped`.
    pub fn resume_user(&mut self, id: i64, now: i64) -> Result<Option<User>, StoreError> {
        let changed = self.conn.execute(
            "UPDATE users
                SET state = 'stopped', suspended_at = NULL,
                    suspended_reason = '', updated_at = ?1
              WHERE id = ?2 AND state = 'suspended'",
            params![now, id],
        )?;
        if changed != 1 {
            return Ok(None);
        }
        self.user(id)
    }

    /// Users whose retention period has expired.
    pub fn expired(&self, now: i64, retention_days: i64) -> Result<Vec<User>, StoreError> {
        let cutoff = now - retention_days.max(0) * 86_400;
        let mut statement = self.conn.prepare(
            "SELECT id, username, display_name, email, role, disabled, root, php, state,
                    quota_mb, quota_inodes, deleted_at, created_at, package_id,
                    suspended_at, suspended_reason
               FROM users
              WHERE state = 'deleted' AND deleted_at <= ?1
              ORDER BY deleted_at",
        )?;
        let rows = statement.query_map(params![cutoff], row_to_user)?;
        let mut users = Vec::new();
        for row in rows {
            users.push(row?);
        }
        Ok(users)
    }

    /// Remove a purged user row. Ids are never reused.
    pub fn remove(&mut self, id: i64) -> Result<bool, StoreError> {
        let changed = self
            .conn
            .execute("DELETE FROM users WHERE id = ?1", params![id])?;
        Ok(changed == 1)
    }

    /// Bind a hostname (with web path) to a user in the pending state.
    pub fn add_domain(
        &mut self,
        host: &str,
        user_id: i64,
        web_path: &str,
        php: &str,
        token: &str,
    ) -> Result<(), StoreError> {
        self.add_domain_full(
            host, user_id, "php", web_path, php, "{}", "[]", false, None, None, token,
        )
    }

    /// Bind a hostname with an explicit three-kind target in pending state.
    #[allow(clippy::too_many_arguments)]
    pub fn add_domain_full(
        &mut self,
        host: &str,
        user_id: i64,
        target_kind: &str,
        web_path: &str,
        php: &str,
        php_settings_json: &str,
        php_extensions_json: &str,
        spa_fallback: bool,
        app_id: Option<i64>,
        target_port: Option<u16>,
        token: &str,
    ) -> Result<(), StoreError> {
        if self.user(user_id)?.is_none() {
            return Err(StoreError::NotFound(user_id));
        }
        let inserted = self.conn.execute(
            "INSERT INTO domains
                 (host, user_id, target_kind, web_path, php, php_settings_json,
                  php_extensions_json, spa_fallback, app_id, target_port, verify_token)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                host,
                user_id,
                target_kind,
                web_path,
                php,
                php_settings_json,
                php_extensions_json,
                spa_fallback as i64,
                app_id,
                target_port.map(i64::from),
                token
            ],
        );
        match inserted {
            Ok(_) => Ok(()),
            Err(rusqlite::Error::SqliteFailure(error, _))
                if error.code == ErrorCode::ConstraintViolation =>
            {
                Err(StoreError::DuplicateDomain(host.to_string()))
            }
            Err(error) => Err(error.into()),
        }
    }

    /// Remove a hostname, returning the user that owned it.
    pub fn remove_domain(&mut self, host: &str) -> Result<Option<i64>, StoreError> {
        let owner: Option<i64> = self
            .conn
            .query_row(
                "SELECT user_id FROM domains WHERE host = ?1",
                params![host],
                |row| row.get(0),
            )
            .optional()?;
        if owner.is_some() {
            self.conn
                .execute("DELETE FROM domains WHERE host = ?1", params![host])?;
        }
        Ok(owner)
    }

    /// User that owns a hostname, if any.
    pub fn domain_owner(&self, host: &str) -> Result<Option<i64>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT user_id FROM domains WHERE host = ?1",
                params![host],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Remove every hostname bound to a user; returns how many were removed.
    pub fn remove_domains_for(&mut self, user_id: i64) -> Result<usize, StoreError> {
        Ok(self
            .conn
            .execute("DELETE FROM domains WHERE user_id = ?1", params![user_id])?)
    }

    /// Every hostname binding, ordered by host.
    pub fn domains(&self) -> Result<Vec<Domain>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT host, user_id, target_kind, web_path, php, php_settings_json,
                    php_extensions_json, spa_fallback, app_id, target_port,
                    verify_token, verify_status, verified_at, checked_at, failed_at,
                    tls_mode, tls_source, tls_status, tls_expires_at, tls_checked_at, tls_error
               FROM domains ORDER BY host",
        )?;
        let rows = statement.query_map([], row_to_domain)?;
        let mut domains = Vec::new();
        for row in rows {
            domains.push(row?);
        }
        Ok(domains)
    }

    /// Look up one binding.
    pub fn domain(&self, host: &str) -> Result<Option<Domain>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT host, user_id, target_kind, web_path, php, php_settings_json,
                        php_extensions_json, spa_fallback, app_id, target_port,
                        verify_token, verify_status, verified_at, checked_at, failed_at,
                        tls_mode, tls_source, tls_status, tls_expires_at, tls_checked_at, tls_error
                   FROM domains WHERE host = ?1",
                params![host],
                row_to_domain,
            )
            .optional()?)
    }

    /// Update a domain's web path and PHP version (php target compatibility).
    pub fn update_domain(
        &mut self,
        host: &str,
        user_id: i64,
        web_path: &str,
        php: &str,
    ) -> Result<bool, StoreError> {
        let changed = self.conn.execute(
            "UPDATE domains SET web_path = ?1, php = ?2
              WHERE host = ?3 AND user_id = ?4",
            params![web_path, php, host, user_id],
        )?;
        Ok(changed == 1)
    }

    /// Replace a domain's explicit target fields.
    #[allow(clippy::too_many_arguments)]
    pub fn update_domain_full(
        &mut self,
        host: &str,
        user_id: i64,
        target_kind: &str,
        web_path: &str,
        php: &str,
        php_settings_json: &str,
        php_extensions_json: &str,
        spa_fallback: bool,
        app_id: Option<i64>,
        target_port: Option<u16>,
    ) -> Result<bool, StoreError> {
        let changed = self.conn.execute(
            "UPDATE domains
                SET target_kind = ?1, web_path = ?2, php = ?3,
                    php_settings_json = ?4, php_extensions_json = ?5,
                    spa_fallback = ?6, app_id = ?7, target_port = ?8
              WHERE host = ?9 AND user_id = ?10",
            params![
                target_kind,
                web_path,
                php,
                php_settings_json,
                php_extensions_json,
                spa_fallback as i64,
                app_id,
                target_port.map(i64::from),
                host,
                user_id
            ],
        )?;
        Ok(changed == 1)
    }

    /// Replace per-domain TLS policy/status metadata.
    #[allow(clippy::too_many_arguments)]
    pub fn update_domain_tls(
        &mut self,
        host: &str,
        mode: &str,
        status: &str,
        expires_at: Option<i64>,
        checked_at: Option<i64>,
        error: &str,
    ) -> Result<bool, StoreError> {
        let changed = self.conn.execute(
            "UPDATE domains
                SET tls_mode = ?1, tls_status = ?2, tls_expires_at = ?3,
                    tls_checked_at = ?4, tls_error = ?5
              WHERE host = ?6",
            params![mode, status, expires_at, checked_at, error, host],
        )?;
        Ok(changed == 1)
    }

    /// Store a sealed custom certificate/key bundle for one domain and mark
    /// the domain as custom TLS pending helper convergence.
    pub fn set_domain_custom_tls(
        &mut self,
        host: &str,
        sealed: &secrets::SealedSecret,
        now: i64,
    ) -> Result<bool, StoreError> {
        if self.domain_owner(host)?.is_none() {
            return Ok(false);
        }
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO domain_custom_tls
                 (domain_host, nonce, ciphertext, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?4)
             ON CONFLICT(domain_host) DO UPDATE SET
                 nonce = excluded.nonce,
                 ciphertext = excluded.ciphertext,
                 updated_at = excluded.updated_at",
            params![host, sealed.nonce, sealed.ciphertext, now],
        )?;
        tx.execute(
            "UPDATE domains
                SET tls_source = 'custom',
                    tls_mode = CASE WHEN tls_mode = 'off' THEN 'on' ELSE tls_mode END,
                    tls_status = 'pending', tls_expires_at = NULL,
                    tls_checked_at = NULL, tls_error = ''
              WHERE host = ?1",
            params![host],
        )?;
        tx.commit()?;
        Ok(true)
    }

    /// Remove a domain's custom certificate and return it to ACME/mode state.
    pub fn clear_domain_custom_tls(&mut self, host: &str, _now: i64) -> Result<bool, StoreError> {
        if self.domain_owner(host)?.is_none() {
            return Ok(false);
        }
        let tx = self.conn.transaction()?;
        tx.execute(
            "DELETE FROM domain_custom_tls WHERE domain_host = ?1",
            params![host],
        )?;
        tx.execute(
            "UPDATE domains
                SET tls_source = 'acme',
                    tls_status = CASE WHEN tls_mode = 'off' THEN 'disabled' ELSE 'pending' END,
                    tls_expires_at = NULL, tls_checked_at = NULL, tls_error = ''
              WHERE host = ?1",
            params![host],
        )?;
        tx.commit()?;
        Ok(true)
    }

    /// Load the sealed custom certificate/key bundle for one domain.
    pub fn domain_custom_tls(
        &self,
        host: &str,
    ) -> Result<Option<secrets::SealedSecret>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT nonce, ciphertext FROM domain_custom_tls WHERE domain_host = ?1",
                params![host],
                |row| {
                    Ok(secrets::SealedSecret {
                        nonce: row.get(0)?,
                        ciphertext: row.get(1)?,
                    })
                },
            )
            .optional()?)
    }

    /// Record a successful verification for display purposes.
    pub fn mark_verified(&mut self, host: &str, now: i64) -> Result<(), StoreError> {
        self.conn.execute(
            "UPDATE domains
                SET verify_status = 'verified', verified_at = ?2, checked_at = ?2,
                    failed_at = NULL
              WHERE host = ?1",
            params![host, now],
        )?;
        Ok(())
    }

    /// Record a re-validation failure inside the grace window.
    pub fn mark_failing(&mut self, host: &str, now: i64) -> Result<(), StoreError> {
        self.conn.execute(
            "UPDATE domains
                SET verify_status = 'failing', checked_at = ?2,
                    failed_at = COALESCE(failed_at, ?2)
              WHERE host = ?1",
            params![host, now],
        )?;
        Ok(())
    }

    /// Record a failed attempt; the binding returns to pending.
    pub fn mark_checked(&mut self, host: &str, now: i64) -> Result<(), StoreError> {
        self.conn.execute(
            "UPDATE domains
                SET verify_status = 'pending', verified_at = NULL, checked_at = ?2,
                    failed_at = NULL
              WHERE host = ?1",
            params![host, now],
        )?;
        Ok(())
    }

    /// All databases for a user (including rows waiting to be dropped).
    pub fn user_databases(&self, user_id: i64) -> Result<Vec<UserDatabase>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT d.id, d.user_id, d.name, d.state, d.created_at, d.password_user,
                    COALESCE(s.version, 0), s.rotated_at
               FROM databases d
               LEFT JOIN database_secrets s ON s.database_id = d.id
              WHERE d.user_id = ?1 ORDER BY d.id",
        )?;
        let rows = statement.query_map(params![user_id], row_to_database)?;
        let mut databases = Vec::new();
        for row in rows {
            databases.push(row?);
        }
        Ok(databases)
    }

    /// Whether any database row (active or deleting) uses this name.
    pub fn database_name_exists(&self, name: &str) -> Result<bool, StoreError> {
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM databases WHERE name = ?1",
            params![name],
            |row| row.get(0),
        )?;
        Ok(count > 0)
    }

    /// Look up one database row.
    pub fn user_database(&self, id: i64) -> Result<Option<UserDatabase>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT d.id, d.user_id, d.name, d.state, d.created_at, d.password_user,
                        COALESCE(s.version, 0), s.rotated_at
                   FROM databases d
                   LEFT JOIN database_secrets s ON s.database_id = d.id
                  WHERE d.id = ?1",
                params![id],
                row_to_database,
            )
            .optional()?)
    }

    /// Request a new custom-named database for a user without a password user.
    pub fn add_user_database(
        &mut self,
        user_id: i64,
        name: &str,
        now: i64,
    ) -> Result<UserDatabase, StoreError> {
        self.add_user_database_with_secret(user_id, name, None, now)
    }

    /// Insert a database row and, optionally, its first sealed password secret.
    pub fn add_user_database_with_secret(
        &mut self,
        user_id: i64,
        name: &str,
        secret: Option<&secrets::SealedSecret>,
        now: i64,
    ) -> Result<UserDatabase, StoreError> {
        if self.user(user_id)?.is_none() {
            return Err(StoreError::NotFound(user_id));
        }
        let password_user = i64::from(secret.is_some());
        let tx = self.conn.transaction()?;
        let inserted = tx.execute(
            "INSERT INTO databases (user_id, name, state, password_user, created_at)
             VALUES (?1, ?2, 'active', ?3, ?4)",
            params![user_id, name, password_user, now],
        );
        match inserted {
            Ok(_) => {}
            Err(rusqlite::Error::SqliteFailure(error, _))
                if error.code == ErrorCode::ConstraintViolation =>
            {
                return Err(StoreError::DuplicateDatabaseName(name.to_string()));
            }
            Err(error) => return Err(error.into()),
        }
        let id: i64 = tx.query_row(
            "SELECT id FROM databases WHERE name = ?1",
            params![name],
            |row| row.get(0),
        )?;
        if let Some(secret) = secret {
            tx.execute(
                "INSERT INTO database_secrets
                     (database_id, ciphertext, nonce, version, created_at, rotated_at)
                 VALUES (?1, ?2, ?3, 1, ?4, ?4)",
                params![id, secret.ciphertext, secret.nonce, now],
            )?;
        }
        tx.commit()?;
        self.user_database(id)?.ok_or(StoreError::NotFound(user_id))
    }

    /// Read the sealed password secret for one database.
    pub fn database_secret(&self, database_id: i64) -> Result<Option<DatabaseSecret>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT ciphertext, nonce, version, created_at, rotated_at
                   FROM database_secrets WHERE database_id = ?1",
                params![database_id],
                |row| {
                    Ok(DatabaseSecret {
                        sealed: secrets::SealedSecret {
                            ciphertext: row.get(0)?,
                            nonce: row.get(1)?,
                        },
                        version: row.get::<_, i64>(2)? as u32,
                        created_at: row.get(3)?,
                        rotated_at: row.get(4)?,
                    })
                },
            )
            .optional()?)
    }

    /// Enable a database's password account with a new version-1 secret.
    pub fn enable_database_password(
        &mut self,
        user_id: i64,
        database_id: i64,
        secret: &secrets::SealedSecret,
        now: i64,
    ) -> Result<Option<UserDatabase>, StoreError> {
        let tx = self.conn.transaction()?;
        let changed = tx.execute(
            "UPDATE databases SET password_user = 1
              WHERE id = ?1 AND user_id = ?2 AND state = 'active'",
            params![database_id, user_id],
        )?;
        if changed == 0 {
            return Ok(None);
        }
        tx.execute(
            "INSERT INTO database_secrets
                 (database_id, ciphertext, nonce, version, created_at, rotated_at)
             VALUES (?1, ?2, ?3, 1, ?4, ?4)
             ON CONFLICT(database_id) DO UPDATE SET
                 ciphertext = excluded.ciphertext,
                 nonce = excluded.nonce,
                 version = 1,
                 created_at = excluded.created_at,
                 rotated_at = excluded.rotated_at",
            params![database_id, secret.ciphertext, secret.nonce, now],
        )?;
        tx.commit()?;
        self.user_database(database_id)
    }

    /// Disable a database's password account and erase its stored secret.
    pub fn disable_database_password(
        &mut self,
        user_id: i64,
        database_id: i64,
    ) -> Result<Option<UserDatabase>, StoreError> {
        let tx = self.conn.transaction()?;
        let changed = tx.execute(
            "UPDATE databases SET password_user = 0
              WHERE id = ?1 AND user_id = ?2 AND state = 'active'",
            params![database_id, user_id],
        )?;
        if changed == 0 {
            return Ok(None);
        }
        tx.execute(
            "DELETE FROM database_secrets WHERE database_id = ?1",
            params![database_id],
        )?;
        tx.commit()?;
        self.user_database(database_id)
    }

    /// Rotate a database's password secret, incrementing its version.
    pub fn rotate_database_password(
        &mut self,
        user_id: i64,
        database_id: i64,
        secret: &secrets::SealedSecret,
        now: i64,
    ) -> Result<Option<UserDatabase>, StoreError> {
        let tx = self.conn.transaction()?;
        let owned: i64 = tx.query_row(
            "SELECT COUNT(*) FROM databases
              WHERE id = ?1 AND user_id = ?2 AND state = 'active' AND password_user = 1",
            params![database_id, user_id],
            |row| row.get(0),
        )?;
        if owned == 0 {
            return Ok(None);
        }
        let changed = tx.execute(
            "UPDATE database_secrets
                SET ciphertext = ?1, nonce = ?2, version = version + 1, rotated_at = ?3
              WHERE database_id = ?4",
            params![secret.ciphertext, secret.nonce, now, database_id],
        )?;
        if changed == 0 {
            return Ok(None);
        }
        tx.commit()?;
        self.user_database(database_id)
    }

    /// Mark a database row for helper-driven deletion. Returns whether it was active.
    pub fn mark_database_deleting(
        &mut self,
        user_id: i64,
        database_id: i64,
    ) -> Result<bool, StoreError> {
        let changed = self.conn.execute(
            "UPDATE databases SET state = 'deleting'
              WHERE id = ?1 AND user_id = ?2 AND state = 'active'",
            params![database_id, user_id],
        )?;
        Ok(changed == 1)
    }

    /// Remove a database row after the helper has dropped it.
    pub fn remove_user_database(
        &mut self,
        user_id: i64,
        database_id: i64,
    ) -> Result<bool, StoreError> {
        let changed = self.conn.execute(
            "DELETE FROM databases WHERE id = ?1 AND user_id = ?2",
            params![database_id, user_id],
        )?;
        Ok(changed == 1)
    }

    /// Remove all database rows for a user after their MariaDB databases are dropped.
    pub fn remove_user_databases(&mut self, user_id: i64) -> Result<usize, StoreError> {
        Ok(self
            .conn
            .execute("DELETE FROM databases WHERE user_id = ?1", params![user_id])?)
    }

    /// Record backup metadata for an active user database.
    #[allow(clippy::too_many_arguments)]
    pub fn add_database_backup(
        &mut self,
        user_id: i64,
        database_id: i64,
        label: &str,
        size_bytes: u64,
        checksum_sha256: &str,
        status: &str,
        now: i64,
    ) -> Result<Option<DatabaseBackup>, StoreError> {
        let tx = self.conn.transaction()?;
        let owned: i64 = tx.query_row(
            "SELECT COUNT(*) FROM databases
              WHERE id = ?1 AND user_id = ?2 AND state = 'active'",
            params![database_id, user_id],
            |row| row.get(0),
        )?;
        if owned == 0 {
            return Ok(None);
        }
        tx.execute(
            "INSERT INTO database_backups
                 (database_id, label, size_bytes, checksum_sha256, status,
                  created_at, completed_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
            params![
                database_id,
                label,
                size_bytes as i64,
                checksum_sha256,
                status,
                now
            ],
        )?;
        let id = tx.last_insert_rowid();
        tx.commit()?;
        Ok(Some(DatabaseBackup {
            id,
            database_id,
            user_id,
            label: label.to_string(),
            size_bytes,
            checksum_sha256: checksum_sha256.to_string(),
            status: status.to_string(),
            created_at: now,
            completed_at: Some(now),
        }))
    }

    /// All recorded backup metadata rows for one active user database.
    pub fn database_backups(
        &self,
        user_id: i64,
        database_id: i64,
    ) -> Result<Vec<DatabaseBackup>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT b.id, b.database_id, d.user_id, b.label, b.size_bytes,
                    b.checksum_sha256, b.status, b.created_at, b.completed_at
               FROM database_backups b
               JOIN databases d ON d.id = b.database_id
              WHERE b.database_id = ?1 AND d.user_id = ?2
              ORDER BY b.id DESC",
        )?;
        let rows = statement.query_map(params![database_id, user_id], row_to_backup)?;
        let mut backups = Vec::new();
        for row in rows {
            backups.push(row?);
        }
        Ok(backups)
    }

    /// Delete one backup metadata row owned by the user.
    pub fn remove_database_backup(
        &self,
        user_id: i64,
        database_id: i64,
        backup_id: i64,
    ) -> Result<bool, StoreError> {
        let changed = self.conn.execute(
            "DELETE FROM database_backups
              WHERE id = ?1 AND database_id = ?2
                AND database_id IN (
                    SELECT id FROM databases WHERE id = ?2 AND user_id = ?3 AND state = 'active'
                )",
            params![backup_id, database_id, user_id],
        )?;
        Ok(changed == 1)
    }

    /// Update the recorded byte size for one database row.
    pub fn set_database_size(
        &mut self,
        database_id: i64,
        size_bytes: u64,
    ) -> Result<(), StoreError> {
        self.conn.execute(
            "UPDATE databases SET size_bytes = ?1 WHERE id = ?2",
            params![size_bytes as i64, database_id],
        )?;
        Ok(())
    }

    /// Insert or replace the latest usage snapshot for one user.
    pub fn upsert_user_usage(&mut self, usage: &UserUsage) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO user_usage
                 (user_id, disk_bytes, database_bytes, database_over_quota,
                  cpu_usage_usec, memory_bytes, tasks, io_read_bytes, io_write_bytes,
                  app_log_bytes, cron_log_bytes, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
             ON CONFLICT(user_id) DO UPDATE SET
                 disk_bytes = excluded.disk_bytes,
                 database_bytes = excluded.database_bytes,
                 database_over_quota = excluded.database_over_quota,
                 cpu_usage_usec = excluded.cpu_usage_usec,
                 memory_bytes = excluded.memory_bytes,
                 tasks = excluded.tasks,
                 io_read_bytes = excluded.io_read_bytes,
                 io_write_bytes = excluded.io_write_bytes,
                 app_log_bytes = excluded.app_log_bytes,
                 cron_log_bytes = excluded.cron_log_bytes,
                 updated_at = excluded.updated_at",
            params![
                usage.user_id,
                usage.disk_bytes as i64,
                usage.database_bytes as i64,
                usage.database_over_quota as i64,
                usage.cpu_usage_usec as i64,
                usage.memory_bytes as i64,
                usage.tasks as i64,
                usage.io_read_bytes as i64,
                usage.io_write_bytes as i64,
                usage.app_log_bytes as i64,
                usage.cron_log_bytes as i64,
                usage.updated_at
            ],
        )?;
        Ok(())
    }

    /// Latest usage snapshot for one user, if measured yet.
    pub fn user_usage(&self, user_id: i64) -> Result<Option<UserUsage>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT user_id, disk_bytes, database_bytes, database_over_quota,
                        cpu_usage_usec, memory_bytes, tasks, io_read_bytes, io_write_bytes,
                        app_log_bytes, cron_log_bytes, updated_at
                   FROM user_usage WHERE user_id = ?1",
                params![user_id],
                row_to_user_usage,
            )
            .optional()?)
    }

    /// Aggregate disk/database bytes and over-quota account count.
    pub fn usage_totals(&self) -> Result<(u64, u64, i64), StoreError> {
        Ok(self.conn.query_row(
            "SELECT COALESCE(SUM(disk_bytes), 0), COALESCE(SUM(database_bytes), 0),
                    COALESCE(SUM(database_over_quota), 0)
               FROM user_usage",
            [],
            |row| {
                Ok((
                    row.get::<_, i64>(0)? as u64,
                    row.get::<_, i64>(1)? as u64,
                    row.get::<_, i64>(2)?,
                ))
            },
        )?)
    }

    /// Count usage snapshots, apps, active deployments and active backup jobs.
    pub fn capacity_counts(&self) -> Result<CapacityCounts, StoreError> {
        Ok(self.conn.query_row(
            "SELECT
                 (SELECT COUNT(*) FROM user_usage),
                 (SELECT COUNT(*) FROM apps),
                 (SELECT COUNT(*) FROM apps WHERE enabled = 1),
                 (SELECT COUNT(*) FROM app_deployments
                   WHERE status IN ('pending', 'running')),
                 (SELECT COUNT(*) FROM account_backups
                   WHERE status IN ('pending', 'running'))",
            [],
            |row| {
                Ok(CapacityCounts {
                    usage_snapshots: row.get::<_, i64>(0)? as u64,
                    apps_total: row.get::<_, i64>(1)? as u64,
                    apps_enabled: row.get::<_, i64>(2)? as u64,
                    app_deployments_active: row.get::<_, i64>(3)? as u64,
                    account_backups_active: row.get::<_, i64>(4)? as u64,
                })
            },
        )?)
    }

    /// Create a pending account backup/restore job.
    pub fn create_account_backup(
        &mut self,
        user_id: i64,
        operation: &str,
        archive_path: &str,
        now: i64,
    ) -> Result<AccountBackup, StoreError> {
        let tx = self.conn.transaction()?;
        let exists: i64 = tx.query_row(
            "SELECT COUNT(*) FROM users WHERE id = ?1",
            params![user_id],
            |row| row.get(0),
        )?;
        if exists == 0 {
            return Err(StoreError::NotFound(user_id));
        }
        let inserted = tx.execute(
            "INSERT INTO account_backups (user_id, operation, archive_path, created_at)
             VALUES (?1, ?2, ?3, ?4)",
            params![user_id, operation, archive_path, now],
        );
        match inserted {
            Ok(_) => {}
            Err(rusqlite::Error::SqliteFailure(error, _))
                if error.code == ErrorCode::ConstraintViolation =>
            {
                return Err(StoreError::BackupJobActive(user_id));
            }
            Err(error) => return Err(error.into()),
        }
        let id = tx.last_insert_rowid();
        tx.commit()?;
        Ok(AccountBackup {
            id,
            user_id,
            operation: operation.to_string(),
            status: "pending".to_string(),
            archive_path: archive_path.to_string(),
            offsite_path: String::new(),
            size_bytes: 0,
            checksum_sha256: String::new(),
            stage: String::new(),
            progress: 0,
            error: String::new(),
            created_at: now,
            started_at: None,
            finished_at: None,
        })
    }

    /// All account backup/restore jobs for one user, newest first.
    pub fn account_backups(&self, user_id: i64) -> Result<Vec<AccountBackup>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT id, user_id, operation, status, archive_path, offsite_path, size_bytes,
                    checksum_sha256, stage, progress, error, created_at,
                    started_at, finished_at
               FROM account_backups WHERE user_id = ?1 ORDER BY id DESC",
        )?;
        let rows = statement.query_map(params![user_id], row_to_account_backup)?;
        let mut jobs = Vec::new();
        for row in rows {
            jobs.push(row?);
        }
        Ok(jobs)
    }

    /// Look up one account backup/restore job.
    pub fn account_backup(&self, id: i64) -> Result<Option<AccountBackup>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, user_id, operation, status, archive_path, offsite_path, size_bytes,
                        checksum_sha256, stage, progress, error, created_at,
                        started_at, finished_at
                   FROM account_backups WHERE id = ?1",
                params![id],
                row_to_account_backup,
            )
            .optional()?)
    }

    /// Active pending/running backup/restore job for a user, if any.
    pub fn active_account_backup(&self, user_id: i64) -> Result<Option<AccountBackup>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, user_id, operation, status, archive_path, offsite_path, size_bytes,
                        checksum_sha256, stage, progress, error, created_at,
                        started_at, finished_at
                   FROM account_backups
                  WHERE user_id = ?1 AND status IN ('pending', 'running')
                  ORDER BY id DESC LIMIT 1",
                params![user_id],
                row_to_account_backup,
            )
            .optional()?)
    }

    /// Queue due scheduled backups for eligible accounts.
    ///
    /// `interval_seconds` is the root-configured cadence. Accounts with an
    /// active backup/restore job are skipped, as are suspended/deleting users.
    pub fn schedule_due_account_backups(
        &mut self,
        interval_seconds: i64,
        now: i64,
    ) -> Result<Vec<AccountBackup>, StoreError> {
        if interval_seconds <= 0 {
            return Ok(Vec::new());
        }
        let tx = self.conn.transaction()?;
        let mut statement = tx.prepare(
            "SELECT u.id FROM users u
              WHERE u.role = 'user'
                AND u.state NOT IN ('deleted', 'deleting', 'suspended')
                AND NOT EXISTS (
                    SELECT 1 FROM account_backups b
                     WHERE b.user_id = u.id AND b.status IN ('pending', 'running')
                )
                AND COALESCE(
                    (SELECT MAX(COALESCE(b.finished_at, b.started_at, b.created_at))
                       FROM account_backups b
                      WHERE b.user_id = u.id AND b.operation = 'backup'), 0
                ) <= ?1
              ORDER BY u.id",
        )?;
        let cutoff = now.saturating_sub(interval_seconds);
        let user_ids: Vec<i64> = statement
            .query_map(params![cutoff], |row| row.get(0))?
            .collect::<Result<Vec<_>, _>>()?;
        drop(statement);
        let mut jobs = Vec::new();
        for user_id in user_ids {
            let inserted = tx.execute(
                "INSERT OR IGNORE INTO account_backups
                     (user_id, operation, archive_path, created_at)
                 VALUES (?1, 'backup', '', ?2)",
                params![user_id, now],
            )?;
            if inserted == 0 {
                continue;
            }
            let id = tx.last_insert_rowid();
            jobs.push(AccountBackup {
                id,
                user_id,
                operation: "backup".to_string(),
                status: "pending".to_string(),
                archive_path: String::new(),
                offsite_path: String::new(),
                size_bytes: 0,
                checksum_sha256: String::new(),
                stage: String::new(),
                progress: 0,
                error: String::new(),
                created_at: now,
                started_at: None,
                finished_at: None,
            });
        }
        tx.commit()?;
        Ok(jobs)
    }

    /// Mark interrupted running backup jobs failed and return pending job ids.
    pub fn recover_pending_account_backups(&mut self, now: i64) -> Result<Vec<i64>, StoreError> {
        self.conn.execute(
            "UPDATE account_backups
                SET status = 'failed', stage = 'interrupted', progress = 0,
                    error = 'helper was interrupted before the job finished',
                    finished_at = ?1
              WHERE status = 'running'",
            params![now],
        )?;
        let mut statement = self
            .conn
            .prepare("SELECT id FROM account_backups WHERE status = 'pending' ORDER BY id")?;
        let rows = statement.query_map([], |row| row.get(0))?;
        let mut ids = Vec::new();
        for row in rows {
            ids.push(row?);
        }
        Ok(ids)
    }

    /// Claim one pending backup/restore job.
    pub fn claim_account_backup(
        &mut self,
        id: i64,
        now: i64,
    ) -> Result<Option<AccountBackup>, StoreError> {
        let changed = self.conn.execute(
            "UPDATE account_backups
                SET status = 'running', stage = 'preparing', progress = 5, started_at = ?1
              WHERE id = ?2 AND status = 'pending'",
            params![now, id],
        )?;
        if changed != 1 {
            return Ok(None);
        }
        self.account_backup(id)
    }

    /// Update stage/progress for a running backup/restore job.
    pub fn update_account_backup_progress(
        &mut self,
        id: i64,
        stage: &str,
        progress: u32,
    ) -> Result<(), StoreError> {
        self.conn.execute(
            "UPDATE account_backups
                SET stage = ?1, progress = MIN(100, ?2)
              WHERE id = ?3 AND status = 'running'",
            params![stage, i64::from(progress.min(100)), id],
        )?;
        Ok(())
    }

    /// Record a completed backup/restore job.
    #[allow(clippy::too_many_arguments)]
    pub fn complete_account_backup(
        &mut self,
        id: i64,
        archive_path: &str,
        offsite_path: &str,
        size_bytes: u64,
        checksum_sha256: &str,
        now: i64,
    ) -> Result<(), StoreError> {
        self.conn.execute(
            "UPDATE account_backups
                SET status = 'completed', stage = 'completed', progress = 100,
                    archive_path = ?1, offsite_path = ?2, size_bytes = ?3,
                    checksum_sha256 = ?4, error = '', finished_at = ?5
              WHERE id = ?6",
            params![
                archive_path,
                offsite_path,
                size_bytes as i64,
                checksum_sha256,
                now,
                id
            ],
        )?;
        Ok(())
    }

    /// Record a failed backup/restore job.
    pub fn fail_account_backup(
        &mut self,
        id: i64,
        stage: &str,
        error: &str,
        now: i64,
    ) -> Result<(), StoreError> {
        self.conn.execute(
            "UPDATE account_backups
                SET status = 'failed', stage = ?1, error = ?2, finished_at = ?3
              WHERE id = ?4",
            params![stage, error, now, id],
        )?;
        Ok(())
    }

    /// Whether a user has an active (pending/running) rename job.
    pub fn active_rename_for_user(&self, user_id: i64) -> Result<Option<RenameJob>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, user_id, old_username, new_username, status, stage,
                        backup_dir, error, created_at, updated_at, completed_at
                   FROM rename_jobs
                  WHERE user_id = ?1 AND status IN ('pending', 'running')
                  ORDER BY id DESC LIMIT 1",
                params![user_id],
                row_to_rename_job,
            )
            .optional()?)
    }

    /// Request an admin-only rename maintenance job for a stopped user.
    pub fn add_rename_job(
        &mut self,
        user_id: i64,
        old_username: &str,
        new_username: &str,
        now: i64,
    ) -> Result<RenameJob, StoreError> {
        let inserted = self.conn.execute(
            "INSERT INTO rename_jobs (user_id, old_username, new_username, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?4)",
            params![user_id, old_username, new_username, now],
        );
        match inserted {
            Ok(_) => {}
            Err(rusqlite::Error::SqliteFailure(error, _))
                if error.code == ErrorCode::ConstraintViolation =>
            {
                return Err(StoreError::RenamePending(user_id));
            }
            Err(error) => return Err(error.into()),
        }
        let id = self.conn.last_insert_rowid();
        self.rename_job(id)?
            .ok_or_else(|| StoreError::RenameConflict)
    }

    /// Look up one rename job.
    pub fn rename_job(&self, id: i64) -> Result<Option<RenameJob>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, user_id, old_username, new_username, status, stage,
                        backup_dir, error, created_at, updated_at, completed_at
                   FROM rename_jobs WHERE id = ?1",
                params![id],
                row_to_rename_job,
            )
            .optional()?)
    }

    /// Latest rename job for a user, if any.
    pub fn latest_rename_job(&self, user_id: i64) -> Result<Option<RenameJob>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, user_id, old_username, new_username, status, stage,
                        backup_dir, error, created_at, updated_at, completed_at
                   FROM rename_jobs WHERE user_id = ?1
                  ORDER BY id DESC LIMIT 1",
                params![user_id],
                row_to_rename_job,
            )
            .optional()?)
    }

    /// All pending or running rename jobs, oldest first.
    pub fn active_rename_jobs(&self) -> Result<Vec<RenameJob>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT id, user_id, old_username, new_username, status, stage,
                    backup_dir, error, created_at, updated_at, completed_at
               FROM rename_jobs
              WHERE status IN ('pending', 'running')
              ORDER BY id",
        )?;
        let rows = statement.query_map([], row_to_rename_job)?;
        let mut jobs = Vec::new();
        for row in rows {
            jobs.push(row?);
        }
        Ok(jobs)
    }

    /// Update the helper-managed progress fields of a rename job.
    #[allow(clippy::too_many_arguments)]
    pub fn update_rename_job(
        &mut self,
        id: i64,
        status: &str,
        stage: &str,
        backup_dir: &str,
        error: &str,
        updated_at: i64,
        completed_at: Option<i64>,
    ) -> Result<(), StoreError> {
        let changed = self.conn.execute(
            "UPDATE rename_jobs
                SET status = ?1, stage = ?2, backup_dir = ?3, error = ?4,
                    updated_at = ?5, completed_at = ?6
              WHERE id = ?7",
            params![
                status,
                stage,
                backup_dir,
                error,
                updated_at,
                completed_at,
                id
            ],
        )?;
        if changed == 0 {
            return Err(StoreError::RenameConflict);
        }
        Ok(())
    }

    /// Atomically switch the user, database names and secret AAD to the new
    /// username; the helper marks cleanup progress separately.
    #[allow(clippy::too_many_arguments)]
    pub fn commit_rename(
        &mut self,
        job_id: i64,
        user_id: i64,
        old_username: &str,
        new_username: &str,
        new_root: &str,
        database_renames: &[(i64, String, Option<secrets::SealedSecret>)],
        now: i64,
    ) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        let updated = tx.execute(
            "UPDATE users SET username = ?1, root = ?2, updated_at = ?3
              WHERE id = ?4 AND username = ?5 AND state = 'stopped'",
            params![new_username, new_root, now, user_id, old_username],
        );
        match updated {
            Ok(1) => {}
            Ok(_) => return Err(StoreError::RenameConflict),
            Err(rusqlite::Error::SqliteFailure(error, _))
                if error.code == ErrorCode::ConstraintViolation =>
            {
                return Err(StoreError::DuplicateUsername(new_username.to_string()));
            }
            Err(error) => return Err(error.into()),
        }
        for (database_id, new_name, sealed) in database_renames {
            let changed = tx.execute(
                "UPDATE databases SET name = ?1 WHERE id = ?2 AND user_id = ?3",
                params![new_name, database_id, user_id],
            )?;
            if changed != 1 {
                return Err(StoreError::RenameConflict);
            }
            if let Some(sealed) = sealed {
                let changed = tx.execute(
                    "UPDATE database_secrets SET ciphertext = ?1, nonce = ?2
                      WHERE database_id = ?3",
                    params![sealed.ciphertext, sealed.nonce, database_id],
                )?;
                if changed != 1 {
                    return Err(StoreError::RenameConflict);
                }
            }
        }
        let changed = tx.execute(
            "UPDATE rename_jobs
                SET status = 'running', stage = 'state_committed', updated_at = ?1
              WHERE id = ?2 AND user_id = ?3 AND status IN ('pending', 'running')",
            params![now, job_id, user_id],
        )?;
        if changed != 1 {
            return Err(StoreError::RenameConflict);
        }
        tx.commit()?;
        Ok(())
    }

    /// Queue one update job; only one pending/running update or check is allowed.
    pub fn add_update_job(
        &mut self,
        target_version: &str,
        now: i64,
    ) -> Result<UpdateJob, StoreError> {
        let tx = self.conn.transaction()?;
        let active_check: Option<i64> = tx
            .query_row(
                "SELECT 1 FROM update_check
                  WHERE id = 1 AND status IN ('pending', 'running')",
                [],
                |row| row.get(0),
            )
            .optional()?;
        if active_check.is_some() {
            return Err(StoreError::UpdateCheckActive);
        }
        let inserted = tx.execute(
            "INSERT INTO update_jobs (target_version, requested_at) VALUES (?1, ?2)",
            params![target_version, now],
        );
        match inserted {
            Ok(_) => {}
            Err(rusqlite::Error::SqliteFailure(error, _))
                if error.code == ErrorCode::ConstraintViolation =>
            {
                return Err(StoreError::UpdateJobActive);
            }
            Err(error) => return Err(error.into()),
        }
        let id = tx.last_insert_rowid();
        tx.commit()?;
        Ok(UpdateJob {
            id,
            target_version: target_version.to_string(),
            status: "pending".to_string(),
            stage: String::new(),
            percent: 0,
            backup_dir: String::new(),
            error: String::new(),
            requested_at: now,
            started_at: None,
            finished_at: None,
        })
    }

    /// Latest update job, if any.
    pub fn latest_update_job(&self) -> Result<Option<UpdateJob>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, target_version, status, stage, percent, backup_dir, error,
                        requested_at, started_at, finished_at
                   FROM update_jobs ORDER BY id DESC LIMIT 1",
                [],
                row_to_update_job,
            )
            .optional()?)
    }

    /// Pending or running update job, if any.
    pub fn active_update_job(&self) -> Result<Option<UpdateJob>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, target_version, status, stage, percent, backup_dir, error,
                        requested_at, started_at, finished_at
                   FROM update_jobs
                  WHERE status IN ('pending', 'running')
                  ORDER BY id DESC LIMIT 1",
                [],
                row_to_update_job,
            )
            .optional()?)
    }

    /// Atomically claim a pending update job and return the updated row.
    pub fn claim_update_job(&mut self, id: i64, now: i64) -> Result<Option<UpdateJob>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "UPDATE update_jobs
                    SET status = 'running', stage = 'claimed', percent = 5,
                        started_at = ?1
                  WHERE id = ?2 AND status = 'pending'
              RETURNING id, target_version, status, stage, percent, backup_dir, error,
                        requested_at, started_at, finished_at",
                params![now, id],
                row_to_update_job,
            )
            .optional()?)
    }

    /// Finish an active update job and return the updated row, if it existed.
    #[allow(clippy::too_many_arguments)]
    pub fn finish_update_job(
        &mut self,
        id: i64,
        status: &str,
        stage: &str,
        backup_dir: &str,
        error: &str,
        now: i64,
    ) -> Result<Option<UpdateJob>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "UPDATE update_jobs
                    SET status = ?1, stage = ?2, backup_dir = ?3, error = ?4,
                        finished_at = ?5,
                        percent = CASE WHEN ?1 = 'completed' THEN 100 ELSE percent END
                  WHERE id = ?6 AND status IN ('pending', 'running')
              RETURNING id, target_version, status, stage, percent, backup_dir, error,
                        requested_at, started_at, finished_at",
                params![status, stage, backup_dir, error, now, id],
                row_to_update_job,
            )
            .optional()?)
    }

    /// Update progress for an active update job and optionally append a log line.
    pub fn set_update_job_progress(
        &mut self,
        id: i64,
        stage: &str,
        percent: Option<i64>,
        message: Option<&str>,
        now: i64,
    ) -> Result<Option<UpdateJob>, StoreError> {
        let tx = self.conn.transaction()?;
        let job = tx
            .query_row(
                "UPDATE update_jobs
                    SET stage = ?1, percent = COALESCE(?2, percent)
                  WHERE id = ?3 AND status IN ('pending', 'running')
              RETURNING id, target_version, status, stage, percent, backup_dir, error,
                        requested_at, started_at, finished_at",
                params![stage, percent, id],
                row_to_update_job,
            )
            .optional()?;
        if let Some(job) = &job {
            if let Some(message) = message {
                tx.execute(
                    "INSERT INTO update_job_logs (job_id, ts, stage, message)
                     VALUES (?1, ?2, ?3, ?4)",
                    params![id, now, job.stage, message],
                )?;
                tx.execute(
                    "DELETE FROM update_job_logs
                      WHERE job_id = ?1
                        AND id NOT IN (
                            SELECT id FROM update_job_logs
                             WHERE job_id = ?1 ORDER BY id DESC LIMIT 200
                        )",
                    params![id],
                )?;
            }
        }
        tx.commit()?;
        Ok(job)
    }

    /// Latest bounded terminal log lines for one update job, oldest first.
    pub fn update_job_logs(
        &self,
        job_id: i64,
        limit: u32,
    ) -> Result<Vec<UpdateJobLog>, StoreError> {
        let limit = i64::from(limit.clamp(1, 500));
        let mut statement = self.conn.prepare(
            "SELECT id, job_id, ts, stage, message FROM (
                 SELECT id, job_id, ts, stage, message
                   FROM update_job_logs
                  WHERE job_id = ?1
                  ORDER BY id DESC
                  LIMIT ?2
             ) ORDER BY id ASC",
        )?;
        let rows = statement.query_map(params![job_id, limit], |row| {
            Ok(UpdateJobLog {
                id: row.get(0)?,
                job_id: row.get(1)?,
                ts: row.get(2)?,
                stage: row.get(3)?,
                message: row.get(4)?,
            })
        })?;
        let mut logs = Vec::new();
        for row in rows {
            logs.push(row?);
        }
        Ok(logs)
    }

    /// Current latest-version check state (singleton row).
    pub fn update_check(&self) -> Result<UpdateCheck, StoreError> {
        Ok(self.conn.query_row(
            "SELECT status, latest_version, error, requested_at, started_at,
                    finished_at, checked_at
               FROM update_check WHERE id = 1",
            [],
            row_to_update_check,
        )?)
    }

    /// Pending or running update check, if any.
    pub fn active_update_check(&self) -> Result<Option<UpdateCheck>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT status, latest_version, error, requested_at, started_at,
                        finished_at, checked_at
                   FROM update_check
                  WHERE id = 1 AND status IN ('pending', 'running')",
                [],
                row_to_update_check,
            )
            .optional()?)
    }

    /// Queue a latest-version check when no update job or check is active.
    pub fn begin_update_check(&mut self, now: i64) -> Result<Option<UpdateCheck>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "UPDATE update_check
                    SET status = 'pending', error = '', requested_at = ?1,
                        started_at = NULL, finished_at = NULL
                  WHERE id = 1
                    AND status NOT IN ('pending', 'running')
                    AND NOT EXISTS (
                        SELECT 1 FROM update_jobs WHERE status IN ('pending', 'running')
                    )
              RETURNING status, latest_version, error, requested_at, started_at,
                        finished_at, checked_at",
                params![now],
                row_to_update_check,
            )
            .optional()?)
    }

    /// Atomically claim a pending latest-version check.
    pub fn claim_update_check(&mut self, now: i64) -> Result<Option<UpdateCheck>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "UPDATE update_check
                    SET status = 'running', started_at = ?1
                  WHERE id = 1 AND status = 'pending'
              RETURNING status, latest_version, error, requested_at, started_at,
                        finished_at, checked_at",
                params![now],
                row_to_update_check,
            )
            .optional()?)
    }

    /// Complete an active latest-version check with a validated version.
    pub fn complete_update_check(
        &mut self,
        latest_version: &str,
        now: i64,
    ) -> Result<Option<UpdateCheck>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "UPDATE update_check
                    SET status = 'completed', latest_version = ?1, error = '',
                        checked_at = ?2, finished_at = ?2
                  WHERE id = 1 AND status = 'running'
              RETURNING status, latest_version, error, requested_at, started_at,
                        finished_at, checked_at",
                params![latest_version, now],
                row_to_update_check,
            )
            .optional()?)
    }

    /// Mark an active latest-version check failed.
    pub fn fail_update_check(
        &mut self,
        error: &str,
        now: i64,
    ) -> Result<Option<UpdateCheck>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "UPDATE update_check
                    SET status = 'failed', error = ?1, finished_at = ?2
                  WHERE id = 1 AND status IN ('pending', 'running')
              RETURNING status, latest_version, error, requested_at, started_at,
                        finished_at, checked_at",
                params![error, now],
                row_to_update_check,
            )
            .optional()?)
    }

    /// Mark a check left running by an interrupted helper as failed.
    pub fn fail_stale_update_check(
        &mut self,
        error: &str,
        now: i64,
    ) -> Result<Option<UpdateCheck>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "UPDATE update_check
                    SET status = 'failed', error = ?1, finished_at = ?2
                  WHERE id = 1 AND status = 'running'
              RETURNING status, latest_version, error, requested_at, started_at,
                        finished_at, checked_at",
                params![error, now],
                row_to_update_check,
            )
            .optional()?)
    }

    /// List API token metadata for one user, oldest first.
    pub fn api_tokens(&self, user_id: i64) -> Result<Vec<ApiToken>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT id, user_id, name, scopes, created_at, expires_at, last_used_at
               FROM api_tokens WHERE user_id = ?1 ORDER BY id",
        )?;
        let rows = statement.query_map(params![user_id], row_to_api_token)?;
        let mut tokens = Vec::new();
        for row in rows {
            tokens.push(row?);
        }
        Ok(tokens)
    }

    /// Look up an API token by its secret hash.
    pub fn api_token_by_hash(&self, token_hash: &[u8]) -> Result<Option<ApiToken>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, user_id, name, scopes, created_at, expires_at, last_used_at
                   FROM api_tokens WHERE token_hash = ?1",
                params![token_hash],
                row_to_api_token,
            )
            .optional()?)
    }

    /// Insert a new API token row (hash only) and return its metadata.
    #[allow(clippy::too_many_arguments)]
    pub fn add_api_token(
        &mut self,
        user_id: i64,
        name: &str,
        token_hash: &[u8],
        scopes: &str,
        expires_at: Option<i64>,
        now: i64,
    ) -> Result<ApiToken, StoreError> {
        if self.user(user_id)?.is_none() {
            return Err(StoreError::NotFound(user_id));
        }
        let inserted = self.conn.execute(
            "INSERT INTO api_tokens
                 (user_id, name, token_hash, scopes, created_at, expires_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![user_id, name, token_hash, scopes, now, expires_at],
        );
        match inserted {
            Ok(_) => {}
            Err(rusqlite::Error::SqliteFailure(error, _))
                if error.code == ErrorCode::ConstraintViolation =>
            {
                return Err(StoreError::DuplicateTokenName(name.to_string()));
            }
            Err(error) => return Err(error.into()),
        }
        let id = self.conn.last_insert_rowid();
        Ok(ApiToken {
            id,
            user_id,
            name: name.to_string(),
            scopes: crate::tokens::parse_scopes(scopes),
            created_at: now,
            expires_at,
            last_used_at: None,
        })
    }

    /// Delete an API token owned by the user.
    pub fn revoke_api_token(&mut self, user_id: i64, token_id: i64) -> Result<bool, StoreError> {
        Ok(self.conn.execute(
            "DELETE FROM api_tokens WHERE id = ?1 AND user_id = ?2",
            params![token_id, user_id],
        )? == 1)
    }

    /// Record successful token use.
    pub fn touch_api_token(&mut self, token_id: i64, now: i64) -> Result<(), StoreError> {
        self.conn.execute(
            "UPDATE api_tokens SET last_used_at = ?2 WHERE id = ?1",
            params![token_id, now],
        )?;
        Ok(())
    }

    /// Read persistent helper-run observability state.
    pub fn helper_state(&self) -> Result<HelperState, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT last_started_at, last_finished_at, last_success_at, last_error,
                        consecutive_failures, total_runs, total_failures
                   FROM helper_state WHERE id = 1",
                [],
                |row| {
                    Ok(HelperState {
                        last_started_at: row.get(0)?,
                        last_finished_at: row.get(1)?,
                        last_success_at: row.get(2)?,
                        last_error: row.get(3)?,
                        consecutive_failures: row.get(4)?,
                        total_runs: row.get(5)?,
                        total_failures: row.get(6)?,
                    })
                },
            )
            .optional()?
            .unwrap_or_default())
    }

    /// Record one helper invocation outcome for metrics.
    pub fn record_helper_run(
        &mut self,
        started_at: i64,
        finished_at: i64,
        ok: bool,
        error: &str,
    ) -> Result<(), StoreError> {
        let bounded: String = error.chars().take(512).collect();
        self.conn.execute(
            "UPDATE helper_state
                SET last_started_at = ?1,
                    last_finished_at = ?2,
                    last_success_at = CASE WHEN ?3 THEN ?2 ELSE last_success_at END,
                    last_error = CASE WHEN ?3 THEN '' ELSE ?4 END,
                    consecutive_failures = CASE WHEN ?3 THEN 0 ELSE consecutive_failures + 1 END,
                    total_runs = total_runs + 1,
                    total_failures = total_failures + CASE WHEN ?3 THEN 0 ELSE 1 END
              WHERE id = 1",
            params![started_at, finished_at, ok, bounded],
        )?;
        Ok(())
    }

    /// Write a consistent SQLite snapshot of panel state to `path`.
    pub fn snapshot_to(&self, path: &Path) -> Result<(), StoreError> {
        let escaped = path
            .to_str()
            .ok_or(StoreError::InvalidRoot)?
            .replace('\'', "\'\'");
        self.conn
            .execute_batch(&format!("VACUUM INTO '{escaped}'"))?;
        Ok(())
    }

    /// Read the incremental nginx bandwidth log cursor.
    pub fn bandwidth_cursor(&self) -> Result<Option<BandwidthCursor>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT path, dev, inode, offset FROM bandwidth_state WHERE id = 1",
                [],
                |row| {
                    Ok(BandwidthCursor {
                        path: row.get(0)?,
                        dev: row.get(1)?,
                        inode: row.get(2)?,
                        offset: row.get(3)?,
                    })
                },
            )
            .optional()?)
    }

    /// Atomically add parsed bandwidth bytes and advance the log cursor.
    pub fn apply_bandwidth_tally(
        &mut self,
        cursor: &BandwidthCursor,
        usage: &[(i64, String, u64)],
        now: i64,
    ) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        for (user_id, period, bytes) in usage {
            if *bytes == 0 {
                continue;
            }
            let bytes = (*bytes).min(i64::MAX as u64) as i64;
            tx.execute(
                "INSERT INTO bandwidth_usage (user_id, period, bytes, updated_at)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(user_id, period) DO UPDATE SET
                     bytes = bandwidth_usage.bytes + excluded.bytes,
                     updated_at = excluded.updated_at",
                params![user_id, period, bytes, now],
            )?;
        }
        tx.execute(
            "INSERT INTO bandwidth_state (id, path, dev, inode, offset, updated_at)
             VALUES (1, ?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(id) DO UPDATE SET
                 path = excluded.path,
                 dev = excluded.dev,
                 inode = excluded.inode,
                 offset = excluded.offset,
                 updated_at = excluded.updated_at",
            params![cursor.path, cursor.dev, cursor.inode, cursor.offset, now],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Read one user's usage and state for a UTC month.
    pub fn bandwidth_record(
        &self,
        user_id: i64,
        period: &str,
    ) -> Result<Option<BandwidthRecord>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT u.id, COALESCE(b.bytes, 0), s.limited_at, s.warned_period
                   FROM users u
                   LEFT JOIN bandwidth_usage b
                          ON b.user_id = u.id AND b.period = ?2
                   LEFT JOIN bandwidth_user_state s ON s.user_id = u.id
                  WHERE u.id = ?1",
                params![user_id, period],
                |row| {
                    Ok(BandwidthRecord {
                        user_id: row.get(0)?,
                        bytes: row.get::<_, i64>(1)? as u64,
                        limited_at: row.get(2)?,
                        warned_period: row.get(3)?,
                    })
                },
            )
            .optional()?)
    }

    /// Read usage and state for every user for a UTC month.
    pub fn bandwidth_records(&self, period: &str) -> Result<Vec<BandwidthRecord>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT u.id, COALESCE(b.bytes, 0), s.limited_at, s.warned_period
               FROM users u
               LEFT JOIN bandwidth_usage b
                      ON b.user_id = u.id AND b.period = ?1
               LEFT JOIN bandwidth_user_state s ON s.user_id = u.id
              ORDER BY u.id",
        )?;
        let rows = statement.query_map(params![period], |row| {
            Ok(BandwidthRecord {
                user_id: row.get(0)?,
                bytes: row.get::<_, i64>(1)? as u64,
                limited_at: row.get(2)?,
                warned_period: row.get(3)?,
            })
        })?;
        let mut records = Vec::new();
        for row in rows {
            records.push(row?);
        }
        Ok(records)
    }

    /// Replace one user's warning/over-limit state (deletes an empty row).
    pub fn set_bandwidth_state(
        &mut self,
        user_id: i64,
        limited_at: Option<i64>,
        warned_period: Option<&str>,
    ) -> Result<(), StoreError> {
        if limited_at.is_none() && warned_period.is_none() {
            self.conn.execute(
                "DELETE FROM bandwidth_user_state WHERE user_id = ?1",
                params![user_id],
            )?;
            return Ok(());
        }
        self.conn.execute(
            "INSERT INTO bandwidth_user_state (user_id, limited_at, warned_period)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(user_id) DO UPDATE SET
                 limited_at = excluded.limited_at,
                 warned_period = excluded.warned_period",
            params![user_id, limited_at, warned_period],
        )?;
        Ok(())
    }

    /// Sum usage and count currently limited users for one UTC month.
    pub fn bandwidth_summary(&self, period: &str) -> Result<(u64, i64), StoreError> {
        Ok(self.conn.query_row(
            "SELECT COALESCE((SELECT SUM(bytes) FROM bandwidth_usage WHERE period = ?1), 0),
                    (SELECT COUNT(*) FROM bandwidth_user_state WHERE limited_at IS NOT NULL)",
            params![period],
            |row| Ok((row.get::<_, i64>(0)? as u64, row.get(1)?)),
        )?)
    }

    /// Delete monthly bandwidth rows older than `before_period` (exclusive).
    pub fn prune_bandwidth_usage(&mut self, before_period: &str) -> Result<usize, StoreError> {
        Ok(self.conn.execute(
            "DELETE FROM bandwidth_usage WHERE period < ?1",
            params![before_period],
        )?)
    }

    /// Latest audit entries, newest first.
    pub fn audit_entries(&self, limit: u32) -> Result<Vec<AuditEntry>, StoreError> {
        let limit = limit.clamp(1, 1000);
        let mut statement = self.conn.prepare(
            "SELECT id, ts, user_id, target_user_id, action, detail
               FROM audit ORDER BY ts DESC, id DESC LIMIT ?1",
        )?;
        let rows = statement.query_map(params![i64::from(limit)], |row| {
            Ok(AuditEntry {
                id: row.get(0)?,
                ts: row.get(1)?,
                user_id: row.get(2)?,
                target_user_id: row.get(3)?,
                action: row.get(4)?,
                detail: row.get(5)?,
            })
        })?;
        let mut entries = Vec::new();
        for row in rows {
            entries.push(row?);
        }
        Ok(entries)
    }

    /// Count active and deleting databases.
    pub fn database_counts(&self) -> Result<(i64, i64), StoreError> {
        Ok(self.conn.query_row(
            "SELECT COALESCE(SUM(CASE WHEN state = 'active' THEN 1 ELSE 0 END), 0),
                    COALESCE(SUM(CASE WHEN state = 'deleting' THEN 1 ELSE 0 END), 0)
               FROM databases",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?)
    }

    /// Count recorded backup metadata rows.
    pub fn backup_count(&self) -> Result<i64, StoreError> {
        Ok(self
            .conn
            .query_row("SELECT COUNT(*) FROM database_backups", [], |row| {
                row.get(0)
            })?)
    }

    /// Count SSH keys.
    pub fn key_count(&self) -> Result<i64, StoreError> {
        Ok(self
            .conn
            .query_row("SELECT COUNT(*) FROM user_keys", [], |row| row.get(0))?)
    }

    /// Count cron jobs.
    pub fn cron_job_count(&self) -> Result<i64, StoreError> {
        Ok(self
            .conn
            .query_row("SELECT COUNT(*) FROM cron_jobs", [], |row| row.get(0))?)
    }

    /// All SSH keys for a user, ordered by id.
    pub fn user_keys(&self, user_id: i64) -> Result<Vec<UserKey>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT id, user_id, name, public_key, fingerprint, created_at
               FROM user_keys WHERE user_id = ?1 ORDER BY id",
        )?;
        let rows = statement.query_map(params![user_id], row_to_key)?;
        let mut keys = Vec::new();
        for row in rows {
            keys.push(row?);
        }
        Ok(keys)
    }

    /// Install one validated SSH key for a user.
    pub fn add_user_key(
        &mut self,
        user_id: i64,
        name: &str,
        public_key: &str,
        fingerprint: &str,
        now: i64,
    ) -> Result<UserKey, StoreError> {
        if self.user(user_id)?.is_none() {
            return Err(StoreError::NotFound(user_id));
        }
        let inserted = self.conn.execute(
            "INSERT INTO user_keys
                 (user_id, name, public_key, fingerprint, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![user_id, name, public_key, fingerprint, now],
        );
        match inserted {
            Ok(_) => {}
            Err(rusqlite::Error::SqliteFailure(error, _))
                if error.code == ErrorCode::ConstraintViolation =>
            {
                let name_taken: Option<i64> = self
                    .conn
                    .query_row(
                        "SELECT 1 FROM user_keys WHERE user_id = ?1 AND name = ?2",
                        params![user_id, name],
                        |row| row.get(0),
                    )
                    .optional()?;
                if name_taken.is_some() {
                    return Err(StoreError::DuplicateKeyName(name.to_string()));
                }
                return Err(StoreError::DuplicateKey(fingerprint.to_string()));
            }
            Err(error) => return Err(error.into()),
        }
        let id: i64 = self.conn.query_row(
            "SELECT id FROM user_keys WHERE user_id = ?1 AND name = ?2",
            params![user_id, name],
            |row| row.get(0),
        )?;
        Ok(UserKey {
            id,
            user_id,
            name: name.to_string(),
            public_key: public_key.to_string(),
            fingerprint: fingerprint.to_string(),
            created_at: now,
        })
    }

    /// Remove one key from a user. Returns whether a row was removed.
    pub fn remove_user_key(&mut self, user_id: i64, key_id: i64) -> Result<bool, StoreError> {
        let changed = self.conn.execute(
            "DELETE FROM user_keys WHERE user_id = ?1 AND id = ?2",
            params![user_id, key_id],
        )?;
        Ok(changed == 1)
    }

    /// All cron jobs for a user, ordered by id.
    pub fn cron_jobs(&self, user_id: i64) -> Result<Vec<CronJob>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT id, user_id, schedule, command, enabled, timeout_seconds,
                    memory_mb, created_at, updated_at
               FROM cron_jobs WHERE user_id = ?1 ORDER BY id",
        )?;
        let rows = statement.query_map(params![user_id], row_to_cron)?;
        let mut jobs = Vec::new();
        for row in rows {
            jobs.push(row?);
        }
        Ok(jobs)
    }

    /// Look up one cron job for a user.
    pub fn cron_job(&self, user_id: i64, job_id: i64) -> Result<Option<CronJob>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, user_id, schedule, command, enabled, timeout_seconds,
                        memory_mb, created_at, updated_at
                   FROM cron_jobs WHERE user_id = ?1 AND id = ?2",
                params![user_id, job_id],
                row_to_cron,
            )
            .optional()?)
    }

    #[allow(clippy::too_many_arguments)]
    /// Add a validated cron job.
    pub fn add_cron_job(
        &mut self,
        user_id: i64,
        schedule: &str,
        command: &str,
        enabled: bool,
        timeout_seconds: u32,
        memory_mb: u32,
        now: i64,
    ) -> Result<CronJob, StoreError> {
        if self.user(user_id)?.is_none() {
            return Err(StoreError::NotFound(user_id));
        }
        self.conn.execute(
            "INSERT INTO cron_jobs
                 (user_id, schedule, command, enabled, timeout_seconds, memory_mb,
                  created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)",
            params![
                user_id,
                schedule,
                command,
                enabled as i64,
                timeout_seconds as i64,
                memory_mb as i64,
                now
            ],
        )?;
        let id = self.conn.last_insert_rowid();
        self.cron_job(user_id, id)?
            .ok_or(StoreError::NotFound(user_id))
    }

    #[allow(clippy::too_many_arguments)]
    /// Update a user's cron job, returning the updated row.
    pub fn update_cron_job(
        &mut self,
        user_id: i64,
        job_id: i64,
        schedule: &str,
        command: &str,
        enabled: bool,
        timeout_seconds: u32,
        memory_mb: u32,
        now: i64,
    ) -> Result<Option<CronJob>, StoreError> {
        let changed = self.conn.execute(
            "UPDATE cron_jobs
                SET schedule = ?1, command = ?2, enabled = ?3,
                    timeout_seconds = ?4, memory_mb = ?5, updated_at = ?6
              WHERE id = ?7 AND user_id = ?8",
            params![
                schedule,
                command,
                enabled as i64,
                timeout_seconds as i64,
                memory_mb as i64,
                now,
                job_id,
                user_id
            ],
        )?;
        if changed == 0 {
            return Ok(None);
        }
        self.cron_job(user_id, job_id)
    }

    /// Replace all cron jobs for a user atomically (tenant crontab wrapper).
    pub fn replace_cron_jobs(
        &mut self,
        user_id: i64,
        jobs: &[(String, String)],
        now: i64,
    ) -> Result<Vec<CronJob>, StoreError> {
        if self.user(user_id)?.is_none() {
            return Err(StoreError::NotFound(user_id));
        }
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM cron_jobs WHERE user_id = ?1", params![user_id])?;
        for (schedule, command) in jobs {
            tx.execute(
                "INSERT INTO cron_jobs
                     (user_id, schedule, command, enabled, timeout_seconds, memory_mb,
                      created_at, updated_at)
                 VALUES (?1, ?2, ?3, 1, ?4, ?5, ?6, ?6)",
                params![
                    user_id,
                    schedule,
                    command,
                    crate::cron::DEFAULT_TIMEOUT_SECONDS as i64,
                    crate::cron::DEFAULT_MEMORY_MB as i64,
                    now
                ],
            )?;
        }
        tx.commit()?;
        self.cron_jobs(user_id)
    }

    /// Remove a cron job from a user. Returns whether a row was removed.
    pub fn remove_cron_job(&mut self, user_id: i64, job_id: i64) -> Result<bool, StoreError> {
        let changed = self.conn.execute(
            "DELETE FROM cron_jobs WHERE id = ?1 AND user_id = ?2",
            params![job_id, user_id],
        )?;
        Ok(changed == 1)
    }

    /// All apps ordered by owner then name.
    pub fn apps(&self) -> Result<Vec<App>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT id, user_id, name, runtime, working_dir, command, env_json,
                    port, autostart, enabled, created_at, updated_at
               FROM apps ORDER BY user_id, name",
        )?;
        let rows = statement.query_map([], row_to_app)?;
        let mut apps = Vec::new();
        for row in rows {
            apps.push(row?);
        }
        Ok(apps)
    }

    /// Apps for one user ordered by id.
    pub fn user_apps(&self, user_id: i64) -> Result<Vec<App>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT id, user_id, name, runtime, working_dir, command, env_json,
                    port, autostart, enabled, created_at, updated_at
               FROM apps WHERE user_id = ?1 ORDER BY id",
        )?;
        let rows = statement.query_map(params![user_id], row_to_app)?;
        let mut apps = Vec::new();
        for row in rows {
            apps.push(row?);
        }
        Ok(apps)
    }

    /// One app by id.
    pub fn app_by_id(&self, id: i64) -> Result<Option<App>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, user_id, name, runtime, working_dir, command, env_json,
                        port, autostart, enabled, created_at, updated_at
                   FROM apps WHERE id = ?1",
                params![id],
                row_to_app,
            )
            .optional()?)
    }

    /// One app by owner and slug.
    pub fn app_by_name(&self, user_id: i64, name: &str) -> Result<Option<App>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, user_id, name, runtime, working_dir, command, env_json,
                        port, autostart, enabled, created_at, updated_at
                   FROM apps WHERE user_id = ?1 AND name = ?2",
                params![user_id, name],
                row_to_app,
            )
            .optional()?)
    }

    /// Insert one app row.
    pub fn add_app(
        &mut self,
        user_id: i64,
        fields: &AppFields,
        now: i64,
    ) -> Result<App, StoreError> {
        if self.user(user_id)?.is_none() {
            return Err(StoreError::NotFound(user_id));
        }
        let inserted = self.conn.execute(
            "INSERT INTO apps
                 (user_id, name, runtime, working_dir, command, env_json, port,
                  autostart, enabled, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?10)",
            params![
                user_id,
                fields.name,
                fields.runtime,
                fields.working_dir,
                fields.command,
                fields.env_json,
                fields.port.map(i64::from),
                fields.autostart as i64,
                fields.enabled as i64,
                now
            ],
        );
        match inserted {
            Ok(_) => {}
            Err(rusqlite::Error::SqliteFailure(error, _))
                if error.code == ErrorCode::ConstraintViolation =>
            {
                return Err(StoreError::DuplicateAppName(fields.name.clone()));
            }
            Err(error) => return Err(error.into()),
        }
        let id = self.conn.last_insert_rowid();
        self.app_by_id(id)?.ok_or(StoreError::MissingApp(id))
    }

    /// Replace an app's validated fields.
    pub fn update_app(
        &mut self,
        user_id: i64,
        app_id: i64,
        fields: &AppFields,
        now: i64,
    ) -> Result<Option<App>, StoreError> {
        let updated = self.conn.execute(
            "UPDATE apps
                SET name = ?1, runtime = ?2, working_dir = ?3, command = ?4,
                    env_json = ?5, port = ?6, autostart = ?7, enabled = ?8,
                    updated_at = ?9
              WHERE id = ?10 AND user_id = ?11",
            params![
                fields.name,
                fields.runtime,
                fields.working_dir,
                fields.command,
                fields.env_json,
                fields.port.map(i64::from),
                fields.autostart as i64,
                fields.enabled as i64,
                now,
                app_id,
                user_id
            ],
        );
        match updated {
            Ok(0) => return Ok(None),
            Ok(_) => {}
            Err(rusqlite::Error::SqliteFailure(error, _))
                if error.code == ErrorCode::ConstraintViolation =>
            {
                return Err(StoreError::DuplicateAppName(fields.name.clone()));
            }
            Err(error) => return Err(error.into()),
        }
        self.app_by_id(app_id)
    }

    /// Update an app's runtime enabled/autostart flags.
    pub fn set_app_runtime(
        &mut self,
        user_id: i64,
        app_id: i64,
        enabled: bool,
        autostart: bool,
        now: i64,
    ) -> Result<Option<App>, StoreError> {
        let updated = self.conn.execute(
            "UPDATE apps SET enabled = ?1, autostart = ?2, updated_at = ?3
              WHERE id = ?4 AND user_id = ?5",
            params![enabled as i64, autostart as i64, now, app_id, user_id],
        )?;
        if updated == 0 {
            return Ok(None);
        }
        self.app_by_id(app_id)
    }

    /// Remove one app row.
    pub fn remove_app(&mut self, user_id: i64, app_id: i64) -> Result<bool, StoreError> {
        let changed = self.conn.execute(
            "DELETE FROM apps WHERE id = ?1 AND user_id = ?2",
            params![app_id, user_id],
        )?;
        Ok(changed == 1)
    }

    /// Whether any domain or path route references an app.
    pub fn app_in_use(&self, app_id: i64) -> Result<bool, StoreError> {
        let domains: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM domains WHERE app_id = ?1",
            params![app_id],
            |row| row.get(0),
        )?;
        let routes: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM domain_path_routes WHERE app_id = ?1",
            params![app_id],
            |row| row.get(0),
        )?;
        Ok(domains > 0 || routes > 0)
    }

    /// Insert or replace the latest measured status for one app.
    pub fn upsert_app_status(&mut self, status: &AppStatus) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO app_status
                 (app_id, state, sub_state, pid, restarts, result, exit_code,
                  memory_bytes, tasks, last_error, log_tail, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
             ON CONFLICT(app_id) DO UPDATE SET
                 state = excluded.state,
                 sub_state = excluded.sub_state,
                 pid = excluded.pid,
                 restarts = excluded.restarts,
                 result = excluded.result,
                 exit_code = excluded.exit_code,
                 memory_bytes = excluded.memory_bytes,
                 tasks = excluded.tasks,
                 last_error = excluded.last_error,
                 log_tail = excluded.log_tail,
                 updated_at = excluded.updated_at",
            params![
                status.app_id,
                status.state,
                status.sub_state,
                i64::from(status.pid),
                i64::from(status.restarts),
                status.result,
                i64::from(status.exit_code),
                status.memory_bytes as i64,
                status.tasks as i64,
                status.last_error,
                status.log_tail,
                status.updated_at,
            ],
        )?;
        Ok(())
    }

    /// Latest recorded status snapshot for one app.
    pub fn app_status(&self, app_id: i64) -> Result<Option<AppStatus>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT app_id, state, sub_state, pid, restarts, result, exit_code,
                        memory_bytes, tasks, last_error, log_tail, updated_at
                   FROM app_status WHERE app_id = ?1",
                params![app_id],
                row_to_app_status,
            )
            .optional()?)
    }

    /// Queue one Composer deployment job for a PHP app.
    pub fn create_app_deployment(
        &mut self,
        app_id: i64,
        user_id: i64,
        now: i64,
    ) -> Result<AppDeployment, StoreError> {
        let inserted = self.conn.execute(
            "INSERT INTO app_deployments (app_id, user_id, requested_at)
             VALUES (?1, ?2, ?3)",
            params![app_id, user_id, now],
        );
        match inserted {
            Ok(_) => {}
            Err(rusqlite::Error::SqliteFailure(error, _))
                if error.code == ErrorCode::ConstraintViolation =>
            {
                return Err(StoreError::AppDeployActive(app_id));
            }
            Err(error) => return Err(error.into()),
        }
        let id = self.conn.last_insert_rowid();
        self.app_deployment(id)?
            .ok_or(StoreError::MissingApp(app_id))
    }

    /// Look up one app deployment by id.
    pub fn app_deployment(&self, id: i64) -> Result<Option<AppDeployment>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, app_id, user_id, status, stage, error, output,
                        requested_at, started_at, finished_at
                   FROM app_deployments WHERE id = ?1",
                params![id],
                row_to_app_deployment,
            )
            .optional()?)
    }

    /// Latest deployment job for one app, newest first.
    pub fn latest_app_deployment(&self, app_id: i64) -> Result<Option<AppDeployment>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, app_id, user_id, status, stage, error, output,
                        requested_at, started_at, finished_at
                   FROM app_deployments WHERE app_id = ?1 ORDER BY id DESC LIMIT 1",
                params![app_id],
                row_to_app_deployment,
            )
            .optional()?)
    }

    /// Active (pending/running) deployment job for one app, if any.
    pub fn active_app_deployment(&self, app_id: i64) -> Result<Option<AppDeployment>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, app_id, user_id, status, stage, error, output,
                        requested_at, started_at, finished_at
                   FROM app_deployments
                  WHERE app_id = ?1 AND status IN ('pending', 'running')
                  ORDER BY id DESC LIMIT 1",
                params![app_id],
                row_to_app_deployment,
            )
            .optional()?)
    }

    /// Mark interrupted deployments failed and return pending deployment ids.
    pub fn recover_pending_app_deployments(&mut self, now: i64) -> Result<Vec<i64>, StoreError> {
        self.conn.execute(
            "UPDATE app_deployments
                SET status = 'failed', stage = 'interrupted',
                    error = 'helper was interrupted before deploy finished',
                    finished_at = ?1
              WHERE status = 'running'",
            params![now],
        )?;
        let mut statement = self
            .conn
            .prepare("SELECT id FROM app_deployments WHERE status = 'pending' ORDER BY id")?;
        let rows = statement.query_map([], |row| row.get(0))?;
        let mut ids = Vec::new();
        for row in rows {
            ids.push(row?);
        }
        Ok(ids)
    }

    /// Atomically claim one pending deployment job.
    pub fn claim_app_deployment(
        &mut self,
        id: i64,
        now: i64,
    ) -> Result<Option<AppDeployment>, StoreError> {
        let changed = self.conn.execute(
            "UPDATE app_deployments
                SET status = 'running', stage = 'preparing', started_at = ?1
              WHERE id = ?2 AND status = 'pending'",
            params![now, id],
        )?;
        if changed != 1 {
            return Ok(None);
        }
        self.app_deployment(id)
    }

    /// Update the stage shown for a running deployment.
    pub fn update_app_deployment_stage(&mut self, id: i64, stage: &str) -> Result<(), StoreError> {
        self.conn.execute(
            "UPDATE app_deployments SET stage = ?1
              WHERE id = ?2 AND status = 'running'",
            params![stage, id],
        )?;
        Ok(())
    }

    /// Record a completed deployment with bounded output.
    pub fn complete_app_deployment(
        &mut self,
        id: i64,
        output: &str,
        now: i64,
    ) -> Result<(), StoreError> {
        self.conn.execute(
            "UPDATE app_deployments
                SET status = 'completed', stage = 'completed', error = '',
                    output = ?1, finished_at = ?2
              WHERE id = ?3",
            params![output, now, id],
        )?;
        Ok(())
    }

    /// Record a failed deployment with bounded error and output.
    pub fn fail_app_deployment(
        &mut self,
        id: i64,
        stage: &str,
        error: &str,
        output: &str,
        now: i64,
    ) -> Result<(), StoreError> {
        self.conn.execute(
            "UPDATE app_deployments
                SET status = 'failed', stage = ?1, error = ?2, output = ?3,
                    finished_at = ?4
              WHERE id = ?5",
            params![stage, error, output, now, id],
        )?;
        Ok(())
    }

    /// Read one user's TOTP record, if enrollment exists.
    pub fn totp(&self, user_id: i64) -> Result<Option<TotpRecord>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT user_id, nonce, ciphertext, enabled, last_used_step,
                        created_at, verified_at
                   FROM user_totp WHERE user_id = ?1",
                params![user_id],
                |row| {
                    Ok(TotpRecord {
                        user_id: row.get(0)?,
                        sealed: secrets::SealedSecret {
                            nonce: row.get(1)?,
                            ciphertext: row.get(2)?,
                        },
                        enabled: row.get::<_, i64>(3)? != 0,
                        last_used_step: row.get(4)?,
                        created_at: row.get(5)?,
                        verified_at: row.get(6)?,
                    })
                },
            )
            .optional()?)
    }

    /// Replace a user's pending TOTP enrollment secret.
    pub fn upsert_totp_setup(
        &mut self,
        user_id: i64,
        sealed: &secrets::SealedSecret,
        now: i64,
    ) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO user_totp
                 (user_id, nonce, ciphertext, enabled, last_used_step, created_at, verified_at)
             VALUES (?1, ?2, ?3, 0, -1, ?4, NULL)
             ON CONFLICT(user_id) DO UPDATE SET
                 nonce = excluded.nonce,
                 ciphertext = excluded.ciphertext,
                 enabled = 0,
                 last_used_step = -1,
                 created_at = excluded.created_at,
                 verified_at = NULL",
            params![user_id, sealed.nonce, sealed.ciphertext, now],
        )?;
        tx.execute(
            "DELETE FROM user_recovery_codes WHERE user_id = ?1",
            params![user_id],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Enable TOTP enrollment with the matched time step and recovery hashes.
    pub fn enable_totp(
        &mut self,
        user_id: i64,
        last_used_step: i64,
        recovery_hashes: &[Vec<u8>],
        now: i64,
    ) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "UPDATE user_totp
                SET enabled = 1, last_used_step = ?1, verified_at = ?2
              WHERE user_id = ?3",
            params![last_used_step, now, user_id],
        )?;
        tx.execute(
            "DELETE FROM user_recovery_codes WHERE user_id = ?1",
            params![user_id],
        )?;
        for hash in recovery_hashes {
            tx.execute(
                "INSERT INTO user_recovery_codes (user_id, code_hash)
                 VALUES (?1, ?2)",
                params![user_id, hash],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Record the last accepted TOTP time step for replay protection.
    pub fn update_totp_last_used(&mut self, user_id: i64, step: i64) -> Result<(), StoreError> {
        self.conn.execute(
            "UPDATE user_totp
                SET last_used_step = MAX(last_used_step, ?1)
              WHERE user_id = ?2",
            params![step, user_id],
        )?;
        Ok(())
    }

    /// Remove a user's TOTP enrollment and all recovery codes.
    pub fn delete_totp(&mut self, user_id: i64) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "DELETE FROM user_recovery_codes WHERE user_id = ?1",
            params![user_id],
        )?;
        tx.execute("DELETE FROM user_totp WHERE user_id = ?1", params![user_id])?;
        tx.commit()?;
        Ok(())
    }

    /// Consume one unused recovery-code hash.
    pub fn consume_recovery_code(
        &mut self,
        user_id: i64,
        hash: &[u8],
        now: i64,
    ) -> Result<bool, StoreError> {
        let changed = self.conn.execute(
            "UPDATE user_recovery_codes
                SET used_at = ?1
              WHERE user_id = ?2 AND code_hash = ?3 AND used_at IS NULL",
            params![now, user_id, hash],
        )?;
        Ok(changed == 1)
    }

    /// Count remaining unused recovery codes.
    pub fn recovery_codes_remaining(&self, user_id: i64) -> Result<u64, StoreError> {
        Ok(self.conn.query_row(
            "SELECT COUNT(*) FROM user_recovery_codes
              WHERE user_id = ?1 AND used_at IS NULL",
            params![user_id],
            |row| row.get::<_, i64>(0).map(|count| count as u64),
        )?)
    }

    /// Add one notification to a user's inbox.
    pub fn add_notification(
        &mut self,
        user_id: i64,
        category: &str,
        severity: &str,
        message: &str,
        now: i64,
    ) -> Result<Notification, StoreError> {
        self.conn.execute(
            "INSERT INTO notifications (user_id, category, severity, message, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![user_id, category, severity, message, now],
        )?;
        let id = self.conn.last_insert_rowid();
        self.conn.execute(
            "DELETE FROM notifications
              WHERE user_id = ?1
                AND id NOT IN (
                    SELECT id FROM notifications
                     WHERE user_id = ?1
                     ORDER BY id DESC LIMIT ?2
                )",
            params![user_id, NOTIFICATION_LIMIT],
        )?;
        Ok(Notification {
            id,
            user_id,
            category: category.to_string(),
            severity: severity.to_string(),
            message: message.to_string(),
            created_at: now,
            read_at: None,
        })
    }

    /// Delete read notifications older than `before`.
    pub fn prune_notifications_read(&mut self, before: i64) -> Result<usize, StoreError> {
        Ok(self.conn.execute(
            "DELETE FROM notifications
              WHERE read_at IS NOT NULL AND read_at < ?1",
            params![before],
        )?)
    }

    /// List a user's notifications newest first.
    pub fn notifications(&self, user_id: i64, limit: u32) -> Result<Vec<Notification>, StoreError> {
        let limit = i64::from(limit.clamp(1, 200));
        let mut statement = self.conn.prepare(
            "SELECT id, user_id, category, severity, message, created_at, read_at
               FROM notifications
              WHERE user_id = ?1
              ORDER BY id DESC LIMIT ?2",
        )?;
        let rows = statement.query_map(params![user_id, limit], |row| {
            Ok(Notification {
                id: row.get(0)?,
                user_id: row.get(1)?,
                category: row.get(2)?,
                severity: row.get(3)?,
                message: row.get(4)?,
                created_at: row.get(5)?,
                read_at: row.get(6)?,
            })
        })?;
        let mut notifications = Vec::new();
        for row in rows {
            notifications.push(row?);
        }
        Ok(notifications)
    }

    /// Mark one notification or all unread notifications for a user as read.
    pub fn mark_notifications_read(
        &mut self,
        user_id: i64,
        id: Option<i64>,
        now: i64,
    ) -> Result<usize, StoreError> {
        let changed = match id {
            Some(id) => self.conn.execute(
                "UPDATE notifications SET read_at = ?1
                  WHERE id = ?2 AND user_id = ?3 AND read_at IS NULL",
                params![now, id, user_id],
            )?,
            None => self.conn.execute(
                "UPDATE notifications SET read_at = ?1
                  WHERE user_id = ?2 AND read_at IS NULL",
                params![now, user_id],
            )?,
        };
        Ok(changed)
    }

    /// Count unread notifications for one user.
    pub fn unread_notifications(&self, user_id: i64) -> Result<u64, StoreError> {
        Ok(self.conn.query_row(
            "SELECT COUNT(*) FROM notifications
              WHERE user_id = ?1 AND read_at IS NULL",
            params![user_id],
            |row| row.get::<_, i64>(0).map(|count| count as u64),
        )?)
    }

    /// All sub-path routes, optionally filtered to one domain host.
    pub fn domain_path_routes(
        &self,
        host: Option<&str>,
    ) -> Result<Vec<DomainPathRoute>, StoreError> {
        let sql = if host.is_some() {
            "SELECT id, domain_host, path_prefix, target_kind, app_id, target_port,
                    web_path, created_at, updated_at
               FROM domain_path_routes WHERE domain_host = ?1 ORDER BY path_prefix, id"
        } else {
            "SELECT id, domain_host, path_prefix, target_kind, app_id, target_port,
                    web_path, created_at, updated_at
               FROM domain_path_routes ORDER BY domain_host, path_prefix, id"
        };
        let mut statement = self.conn.prepare(sql)?;
        let rows = match host {
            Some(host) => statement.query_map(params![host], row_to_domain_route)?,
            None => statement.query_map([], row_to_domain_route)?,
        };
        let mut routes = Vec::new();
        for row in rows {
            routes.push(row?);
        }
        Ok(routes)
    }

    /// One sub-path route by domain and id.
    pub fn domain_path_route(
        &self,
        host: &str,
        route_id: i64,
    ) -> Result<Option<DomainPathRoute>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, domain_host, path_prefix, target_kind, app_id,
                        target_port, web_path, created_at, updated_at
                   FROM domain_path_routes WHERE domain_host = ?1 AND id = ?2",
                params![host, route_id],
                row_to_domain_route,
            )
            .optional()?)
    }

    /// Insert one domain sub-path route.
    #[allow(clippy::too_many_arguments)]
    pub fn add_domain_path_route(
        &mut self,
        host: &str,
        path_prefix: &str,
        target_kind: &str,
        app_id: Option<i64>,
        target_port: Option<u16>,
        web_path: &str,
        now: i64,
    ) -> Result<DomainPathRoute, StoreError> {
        let inserted = self.conn.execute(
            "INSERT INTO domain_path_routes
                 (domain_host, path_prefix, target_kind, app_id, target_port,
                  web_path, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)",
            params![
                host,
                path_prefix,
                target_kind,
                app_id,
                target_port.map(i64::from),
                web_path,
                now
            ],
        );
        match inserted {
            Ok(_) => {}
            Err(rusqlite::Error::SqliteFailure(error, _))
                if error.code == ErrorCode::ConstraintViolation =>
            {
                return Err(StoreError::DuplicateDomainRoute(path_prefix.to_string()));
            }
            Err(error) => return Err(error.into()),
        }
        let id = self.conn.last_insert_rowid();
        self.domain_path_route(host, id)?
            .ok_or(StoreError::DuplicateDomainRoute(path_prefix.to_string()))
    }

    /// Remove one domain sub-path route.
    pub fn remove_domain_path_route(
        &mut self,
        host: &str,
        route_id: i64,
    ) -> Result<bool, StoreError> {
        let changed = self.conn.execute(
            "DELETE FROM domain_path_routes WHERE domain_host = ?1 AND id = ?2",
            params![host, route_id],
        )?;
        Ok(changed == 1)
    }
}

fn row_to_app(row: &Row<'_>) -> rusqlite::Result<App> {
    Ok(App {
        id: row.get(0)?,
        user_id: row.get(1)?,
        name: row.get(2)?,
        runtime: row.get(3)?,
        working_dir: row.get(4)?,
        command: row.get(5)?,
        env_json: row.get(6)?,
        port: row.get::<_, Option<i64>>(7)?.map(|value| value as u16),
        autostart: row.get::<_, i64>(8)? != 0,
        enabled: row.get::<_, i64>(9)? != 0,
        created_at: row.get(10)?,
        updated_at: row.get(11)?,
    })
}

fn row_to_app_status(row: &Row<'_>) -> rusqlite::Result<AppStatus> {
    Ok(AppStatus {
        app_id: row.get(0)?,
        state: row.get(1)?,
        sub_state: row.get(2)?,
        pid: row.get::<_, i64>(3)? as u32,
        restarts: row.get::<_, i64>(4)? as u32,
        result: row.get(5)?,
        exit_code: row.get::<_, i64>(6)? as i32,
        memory_bytes: row.get::<_, i64>(7)? as u64,
        tasks: row.get::<_, i64>(8)? as u64,
        last_error: row.get(9)?,
        log_tail: row.get(10)?,
        updated_at: row.get(11)?,
    })
}

fn row_to_app_deployment(row: &Row<'_>) -> rusqlite::Result<AppDeployment> {
    Ok(AppDeployment {
        id: row.get(0)?,
        app_id: row.get(1)?,
        user_id: row.get(2)?,
        status: row.get(3)?,
        stage: row.get(4)?,
        error: row.get(5)?,
        output: row.get(6)?,
        requested_at: row.get(7)?,
        started_at: row.get(8)?,
        finished_at: row.get(9)?,
    })
}

fn row_to_domain_route(row: &Row<'_>) -> rusqlite::Result<DomainPathRoute> {
    Ok(DomainPathRoute {
        id: row.get(0)?,
        domain_host: row.get(1)?,
        path_prefix: row.get(2)?,
        target_kind: row.get(3)?,
        app_id: row.get(4)?,
        target_port: row.get::<_, Option<i64>>(5)?.map(|value| value as u16),
        web_path: row.get(6)?,
        created_at: row.get(7)?,
        updated_at: row.get(8)?,
    })
}

fn row_to_package(row: &Row<'_>) -> rusqlite::Result<Package> {
    Ok(Package {
        id: row.get(0)?,
        name: row.get(1)?,
        quota_mb: row.get::<_, i64>(2)? as u64,
        quota_inodes: row.get::<_, i64>(3)? as u64,
        bandwidth_mb: row.get::<_, i64>(4)? as u64,
        cpu_quota_percent: row.get::<_, i64>(5)? as u32,
        memory_limit_mb: row.get::<_, i64>(6)? as u64,
        io_weight: row.get::<_, i64>(7)? as u32,
        max_processes: row.get::<_, i64>(8)? as u32,
        bandwidth_rate_kbps: row.get::<_, i64>(9)? as u32,
        max_domains: row.get::<_, i64>(10)? as u32,
        max_databases: row.get::<_, i64>(11)? as u32,
        max_ssh_keys: row.get::<_, i64>(12)? as u32,
        max_cron_jobs: row.get::<_, i64>(13)? as u32,
        sftp_enabled: row.get::<_, i64>(14)? != 0,
        webdav_enabled: row.get::<_, i64>(15)? != 0,
        ssh_shell_enabled: row.get::<_, i64>(16)? != 0,
        php_enabled: row.get::<_, i64>(17)? != 0,
        php_mode: row.get(18)?,
        max_apps: row.get::<_, i64>(19)? as u32,
        cron_enabled: row.get::<_, i64>(20)? != 0,
        default_php: row.get(21)?,
        created_at: row.get(22)?,
        updated_at: row.get(23)?,
    })
}

pub(crate) fn row_to_user(row: &Row<'_>) -> rusqlite::Result<User> {
    Ok(User {
        id: row.get(0)?,
        username: row.get(1)?,
        display_name: row.get(2)?,
        email: row.get(3)?,
        role: row.get(4)?,
        disabled: row.get::<_, i64>(5)? != 0,
        root: row.get(6)?,
        php: row.get(7)?,
        state: row.get(8)?,
        quota_mb: row.get::<_, i64>(9)? as u64,
        quota_inodes: row.get::<_, i64>(10)? as u64,
        deleted_at: row.get(11)?,
        created_at: row.get(12)?,
        package_id: row.get(13)?,
        suspended_at: row.get(14)?,
        suspended_reason: row.get(15)?,
    })
}

fn row_to_domain(row: &Row<'_>) -> rusqlite::Result<Domain> {
    Ok(Domain {
        host: row.get(0)?,
        user_id: row.get(1)?,
        target_kind: row.get(2)?,
        web_path: row.get(3)?,
        php: row.get(4)?,
        php_settings_json: row.get(5)?,
        php_extensions_json: row.get(6)?,
        spa_fallback: row.get::<_, i64>(7)? != 0,
        app_id: row.get(8)?,
        target_port: row.get::<_, Option<i64>>(9)?.map(|value| value as u16),
        token: row.get(10)?,
        status: row.get(11)?,
        verified_at: row.get(12)?,
        checked_at: row.get(13)?,
        failed_at: row.get(14)?,
        tls_mode: row.get(15)?,
        tls_source: row.get(16)?,
        tls_status: row.get(17)?,
        tls_expires_at: row.get(18)?,
        tls_checked_at: row.get(19)?,
        tls_error: row.get(20)?,
    })
}

fn row_to_database(row: &Row<'_>) -> rusqlite::Result<UserDatabase> {
    Ok(UserDatabase {
        id: row.get(0)?,
        user_id: row.get(1)?,
        name: row.get(2)?,
        state: row.get(3)?,
        created_at: row.get(4)?,
        password_user: row.get::<_, i64>(5)? != 0,
        password_version: row.get::<_, i64>(6)? as u32,
        password_rotated_at: row.get(7)?,
    })
}

fn row_to_rename_job(row: &Row<'_>) -> rusqlite::Result<RenameJob> {
    Ok(RenameJob {
        id: row.get(0)?,
        user_id: row.get(1)?,
        old_username: row.get(2)?,
        new_username: row.get(3)?,
        status: row.get(4)?,
        stage: row.get(5)?,
        backup_dir: row.get(6)?,
        error: row.get(7)?,
        created_at: row.get(8)?,
        updated_at: row.get(9)?,
        completed_at: row.get(10)?,
    })
}

fn row_to_update_job(row: &Row<'_>) -> rusqlite::Result<UpdateJob> {
    Ok(UpdateJob {
        id: row.get(0)?,
        target_version: row.get(1)?,
        status: row.get(2)?,
        stage: row.get(3)?,
        percent: row.get(4)?,
        backup_dir: row.get(5)?,
        error: row.get(6)?,
        requested_at: row.get(7)?,
        started_at: row.get(8)?,
        finished_at: row.get(9)?,
    })
}

fn row_to_update_check(row: &Row<'_>) -> rusqlite::Result<UpdateCheck> {
    Ok(UpdateCheck {
        status: row.get(0)?,
        latest_version: row.get(1)?,
        error: row.get(2)?,
        requested_at: row.get(3)?,
        started_at: row.get(4)?,
        finished_at: row.get(5)?,
        checked_at: row.get(6)?,
    })
}

fn row_to_api_token(row: &Row<'_>) -> rusqlite::Result<ApiToken> {
    let scopes: String = row.get(3)?;
    Ok(ApiToken {
        id: row.get(0)?,
        user_id: row.get(1)?,
        name: row.get(2)?,
        scopes: crate::tokens::parse_scopes(&scopes),
        created_at: row.get(4)?,
        expires_at: row.get(5)?,
        last_used_at: row.get(6)?,
    })
}

fn row_to_user_usage(row: &Row<'_>) -> rusqlite::Result<UserUsage> {
    Ok(UserUsage {
        user_id: row.get(0)?,
        disk_bytes: row.get::<_, i64>(1)? as u64,
        database_bytes: row.get::<_, i64>(2)? as u64,
        database_over_quota: row.get::<_, i64>(3)? != 0,
        cpu_usage_usec: row.get::<_, i64>(4)? as u64,
        memory_bytes: row.get::<_, i64>(5)? as u64,
        tasks: row.get::<_, i64>(6)? as u64,
        io_read_bytes: row.get::<_, i64>(7)? as u64,
        io_write_bytes: row.get::<_, i64>(8)? as u64,
        app_log_bytes: row.get::<_, i64>(9)? as u64,
        cron_log_bytes: row.get::<_, i64>(10)? as u64,
        updated_at: row.get(11)?,
    })
}

fn row_to_account_backup(row: &Row<'_>) -> rusqlite::Result<AccountBackup> {
    Ok(AccountBackup {
        id: row.get(0)?,
        user_id: row.get(1)?,
        operation: row.get(2)?,
        status: row.get(3)?,
        archive_path: row.get(4)?,
        offsite_path: row.get(5)?,
        size_bytes: row.get::<_, i64>(6)? as u64,
        checksum_sha256: row.get(7)?,
        stage: row.get(8)?,
        progress: row.get::<_, i64>(9)? as u32,
        error: row.get(10)?,
        created_at: row.get(11)?,
        started_at: row.get(12)?,
        finished_at: row.get(13)?,
    })
}

fn row_to_backup(row: &Row<'_>) -> rusqlite::Result<DatabaseBackup> {
    Ok(DatabaseBackup {
        id: row.get(0)?,
        database_id: row.get(1)?,
        user_id: row.get(2)?,
        label: row.get(3)?,
        size_bytes: row.get::<_, i64>(4)? as u64,
        checksum_sha256: row.get(5)?,
        status: row.get(6)?,
        created_at: row.get(7)?,
        completed_at: row.get(8)?,
    })
}

fn row_to_key(row: &Row<'_>) -> rusqlite::Result<UserKey> {
    Ok(UserKey {
        id: row.get(0)?,
        user_id: row.get(1)?,
        name: row.get(2)?,
        public_key: row.get(3)?,
        fingerprint: row.get(4)?,
        created_at: row.get(5)?,
    })
}

fn row_to_cron(row: &Row<'_>) -> rusqlite::Result<CronJob> {
    Ok(CronJob {
        id: row.get(0)?,
        user_id: row.get(1)?,
        schedule: row.get(2)?,
        command: row.get(3)?,
        enabled: row.get::<_, i64>(4)? != 0,
        timeout_seconds: row.get::<_, i64>(5)? as u32,
        memory_mb: row.get::<_, i64>(6)? as u32,
        created_at: row.get(7)?,
        updated_at: row.get(8)?,
    })
}

#[cfg(test)]
#[path = "store/tests.rs"]
mod tests;
