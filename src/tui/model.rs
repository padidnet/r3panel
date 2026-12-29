//! Pure TUI state and key transitions.
//!
//! The reducer never touches the terminal or SQLite: it maps a key to a state
//! change and, for mutations, an [`Effect`] the runtime executes through the
//! shared service layer. This keeps navigation and action confirmation
//! deterministic and unit-testable.

use crate::control::OverridePatch;
use crate::{config, packages, store, system};

use super::actions::{build_form, confirm_prompt, palette_for, parse_form};
pub use super::actions::{
    ActionChoice, ActionContext, ActionKind, ActionSpec, FieldKind, FormField, FormState,
};

/// Screens in tab order.
pub const SCREENS: [Screen; 9] = [
    Screen::Dashboard,
    Screen::Users,
    Screen::Packages,
    Screen::Domains,
    Screen::Databases,
    Screen::Keys,
    Screen::Cron,
    Screen::Audit,
    Screen::Jobs,
];

/// User-role screens in tab order (tenant-scoped read-only view).
pub const USER_SCREENS: [Screen; 5] = [
    Screen::Dashboard,
    Screen::Domains,
    Screen::Databases,
    Screen::Keys,
    Screen::Cron,
];

/// Active TUI view role.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TuiRole {
    /// Operator/root view over all users and panel administration.
    Root,
    /// Read-only user view scoped to one hosting account.
    User,
}

impl TuiRole {
    /// Short display label.
    pub fn title(self) -> &'static str {
        match self {
            Self::Root => "root",
            Self::User => "user",
        }
    }
}

/// Top-level TUI screens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    /// Panel overview and counts.
    Dashboard,
    /// Hosting users.
    Users,
    /// Hosting packages.
    Packages,
    /// Domain bindings.
    Domains,
    /// Databases across users.
    Databases,
    /// SSH keys across users.
    Keys,
    /// Cron jobs across users.
    Cron,
    /// Recent audit records.
    Audit,
    /// Queue and rename maintenance jobs.
    Jobs,
}

impl Screen {
    /// Zero-based screen index.
    pub fn index(self) -> usize {
        SCREENS
            .iter()
            .position(|screen| *screen == self)
            .unwrap_or(0)
    }

    /// Short display title.
    pub fn title(self) -> &'static str {
        match self {
            Self::Dashboard => "Dashboard",
            Self::Users => "Users",
            Self::Packages => "Packages",
            Self::Domains => "Domains",
            Self::Databases => "Databases",
            Self::Keys => "Keys",
            Self::Cron => "Cron",
            Self::Audit => "Audit",
            Self::Jobs => "Jobs",
        }
    }
}

/// A database row joined with its owning username.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatabaseRow {
    /// Owning username.
    pub username: String,
    /// Database record.
    pub database: store::UserDatabase,
}

/// An SSH key row joined with its owning username.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyRow {
    /// Owning username.
    pub username: String,
    /// Key record.
    pub key: store::UserKey,
}

/// Current-month bandwidth row for one user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BandwidthRow {
    /// User id.
    pub user_id: i64,
    /// Usage and effective limit.
    pub view: system::UserBandwidthView,
}

/// A database backup row joined with its owner and database id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatabaseBackupRow {
    /// Owning username.
    pub username: String,
    /// Owning database id.
    pub database_id: i64,
    /// Backup metadata.
    pub backup: store::DatabaseBackup,
}

/// Effective limits and explicit overrides for one user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LimitsRow {
    /// User id.
    pub user_id: i64,
    /// Explicit overrides.
    pub overrides: packages::UserOverrides,
    /// Effective limits after package + override resolution.
    pub effective: packages::EffectiveLimits,
}

/// A cron job row joined with its owning username.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CronRow {
    /// Owning username.
    pub username: String,
    /// Cron job record.
    pub job: store::CronJob,
}

/// Data loaded for display on every screen.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Data {
    /// Aggregate panel status.
    pub status: system::Status,
    /// Hosting users, ordered by username.
    pub users: Vec<store::User>,
    /// Package definitions, ordered by name.
    pub packages: Vec<packages::Package>,
    /// Domain bindings, ordered by host.
    pub domains: Vec<store::Domain>,
    /// Databases across all users.
    pub databases: Vec<DatabaseRow>,
    /// SSH keys across all users.
    pub keys: Vec<KeyRow>,
    /// Cron jobs across all users.
    pub cron: Vec<CronRow>,
    /// Latest audit records, newest first.
    pub audit: Vec<store::AuditEntry>,
    /// Queue and active rename jobs.
    pub jobs: system::Jobs,
    /// Current-month bandwidth usage per user.
    pub bandwidth: Vec<BandwidthRow>,
    /// Recorded database backup metadata rows.
    pub backups: Vec<DatabaseBackupRow>,
    /// Configured PHP versions from the panel config.
    pub php_versions: Vec<String>,
    /// Effective limits and overrides per user.
    pub limits: Vec<LimitsRow>,
    /// Login throttle metrics snapshot.
    pub throttle: system::ThrottleSnapshot,
    /// Latest rename job per user (includes completed/failed history).
    pub latest_rename_jobs: Vec<store::RenameJob>,
    /// Installed/latest version, check state and latest update job.
    pub update: system::UpdateStatus,
}

impl Data {
    /// Resolve a package id to its display name.
    pub fn package_name(&self, id: Option<i64>) -> String {
        id.and_then(|id| {
            self.packages
                .iter()
                .find(|package| package.id == id)
                .map(|package| package.name.clone())
        })
        .unwrap_or_else(|| "none".to_string())
    }

    /// Current-month bandwidth row for one user.
    pub fn bandwidth_for(&self, user_id: i64) -> Option<&system::UserBandwidthView> {
        self.bandwidth
            .iter()
            .find(|row| row.user_id == user_id)
            .map(|row| &row.view)
    }

    /// Effective limits/overrides row for one user.
    pub fn limits_for(&self, user_id: i64) -> Option<&LimitsRow> {
        self.limits.iter().find(|row| row.user_id == user_id)
    }

    /// Active rename jobs followed by latest jobs not already active.
    pub fn rename_jobs(&self) -> Vec<&store::RenameJob> {
        let mut jobs: Vec<&store::RenameJob> = self.jobs.active_rename_jobs.iter().collect();
        for job in &self.latest_rename_jobs {
            if !jobs.iter().any(|existing| existing.id == job.id) {
                jobs.push(job);
            }
        }
        jobs
    }

    /// Resolve a user id to its username.
    pub fn username(&self, id: i64) -> String {
        self.users
            .iter()
            .find(|user| user.id == id)
            .map(|user| user.username.clone())
            .unwrap_or_else(|| format!("#{id}"))
    }
}

/// Load all TUI data through shared store/system operations.
pub fn load(store: &store::Store, config: &config::Config) -> Result<Data, system::SystemError> {
    load_with_limit(store, config, 200)
}

/// Load all TUI data with an explicit audit record limit.
pub fn load_with_limit(
    store: &store::Store,
    config: &config::Config,
    audit_limit: u32,
) -> Result<Data, system::SystemError> {
    let now = system::now();
    let status = system::status(store, config)?;
    let update = system::update_status(store)?;
    let users = store.users()?;
    let packages = store.packages()?;
    let domains = store.domains()?;
    let audit = system::audit(store, audit_limit)?;
    let jobs = system::jobs(store, config)?;
    let throttle = system::throttle_snapshot(store, now)?;
    let mut databases = Vec::new();
    let mut keys = Vec::new();
    let mut cron = Vec::new();
    let mut bandwidth = Vec::new();
    let mut backups = Vec::new();
    let mut limits = Vec::new();
    let mut latest_rename_jobs = Vec::new();
    for user in &users {
        bandwidth.push(BandwidthRow {
            user_id: user.id,
            view: system::user_bandwidth(store, user.id, now)?,
        });
        let package = match user.package_id {
            Some(id) => store.package_by_id(id)?,
            None => None,
        };
        let overrides = store.user_overrides(user.id)?;
        limits.push(LimitsRow {
            user_id: user.id,
            effective: packages::resolve(
                user.quota_mb,
                user.quota_inodes,
                &user.php,
                package.as_ref(),
                &overrides,
            ),
            overrides,
        });
        if let Some(job) = store.latest_rename_job(user.id)? {
            latest_rename_jobs.push(job);
        }
        for database in store.user_databases(user.id)? {
            for backup in store.database_backups(user.id, database.id)? {
                backups.push(DatabaseBackupRow {
                    username: user.username.clone(),
                    database_id: database.id,
                    backup,
                });
            }
            databases.push(DatabaseRow {
                username: user.username.clone(),
                database,
            });
        }
        for key in store.user_keys(user.id)? {
            keys.push(KeyRow {
                username: user.username.clone(),
                key,
            });
        }
        for job in store.cron_jobs(user.id)? {
            cron.push(CronRow {
                username: user.username.clone(),
                job,
            });
        }
    }
    Ok(Data {
        status,
        users,
        packages,
        domains,
        databases,
        keys,
        cron,
        audit,
        jobs,
        bandwidth,
        backups,
        php_versions: config.php_versions.clone(),
        limits,
        throttle,
        latest_rename_jobs,
        update,
    })
}

/// Pure key abstraction mapped from terminal events by the runtime.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    /// Up arrow.
    Up,
    /// Down arrow.
    Down,
    /// Left arrow.
    Left,
    /// Right arrow.
    Right,
    /// Tab.
    Tab,
    /// Shift-Tab.
    BackTab,
    /// Enter.
    Enter,
    /// Escape.
    Esc,
    /// Backspace.
    Backspace,
    /// Home.
    Home,
    /// End.
    End,
    /// Printable character.
    Char(char),
    /// Control-C.
    CtrlC,
}

/// Open modal overlay.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(clippy::large_enum_variant)]
pub enum Modal {
    /// Keyboard help.
    Help,
    /// Yes/no confirmation for a pending effect.
    Confirm {
        /// Prompt text.
        prompt: String,
        /// Effect executed on confirm.
        effect: Box<Effect>,
    },
    /// Action palette for the active screen.
    ActionMenu {
        /// Available actions.
        choices: Vec<ActionChoice>,
        /// Selected index.
        selected: usize,
    },
    /// Editable action form.
    Form(FormState),
    /// Package picker for one user.
    PackagePicker {
        /// Target user id.
        user_id: i64,
        /// Target username.
        username: String,
        /// Index 0 is `none`, then package rows.
        selected: usize,
    },
}

/// Effect requested by the pure reducer.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(clippy::large_enum_variant)]
pub enum Effect {
    /// Reload all data from the shared layer.
    Refresh,
    /// Change the TUI audit read limit.
    SetAuditLimit {
        /// Record limit (1-1000).
        limit: u32,
    },
    /// Queue a helper-backed latest-version check.
    CheckUpdate,
    /// Test and reload active PHP-FPM services.
    PhpReload,
    /// Queue a signed control-plane update job.
    RequestUpdate {
        /// Target release version (`X.Y.Z`).
        target_version: String,
    },
    /// Queue a chmod/compress/extract file operation.
    FileOperation {
        /// Owning user id.
        user_id: i64,
        /// Display username.
        username: String,
        /// Operation kind.
        kind: String,
        /// Relative path under the account home.
        path: String,
        /// Optional octal mode for chmod.
        mode: Option<String>,
    },
    /// Create a user.
    AddUser {
        /// Username.
        username: String,
        /// Display name.
        display_name: String,
        /// Optional normalized email address.
        email: String,
        /// Plaintext password for hashing/OS handoff.
        password: String,
        /// Explicit weak-password override (bypasses the 12-character minimum).
        allow_weak_password: bool,
        /// Role.
        role: String,
        /// Explicit PHP override (with package).
        php: Option<String>,
        /// Explicit quota override/base.
        quota_mb: Option<u64>,
        /// Explicit inode override.
        quota_inodes: Option<u64>,
        /// Explicit bandwidth override.
        bandwidth_mb: Option<u64>,
        /// Explicit domain limit override.
        max_domains: Option<u32>,
        /// Explicit database limit override.
        max_databases: Option<u32>,
        /// Explicit key limit override.
        max_ssh_keys: Option<u32>,
        /// Explicit cron limit override.
        max_cron_jobs: Option<u32>,
        /// Optional package id.
        package_id: Option<i64>,
    },
    /// Set a user's password.
    SetUserPassword {
        /// User id.
        user_id: i64,
        /// Username.
        username: String,
        /// New plaintext password.
        password: String,
    },
    /// Enable or disable a user.
    SetUserDisabled {
        /// User id.
        user_id: i64,
        /// Username.
        username: String,
        /// Disabled flag.
        disabled: bool,
    },
    /// Change a user's role.
    SetUserRole {
        /// User id.
        user_id: i64,
        /// Username.
        username: String,
        /// Role.
        role: String,
    },
    /// Start one user.
    StartUser {
        /// User id.
        id: i64,
        /// Display name for the status message.
        username: String,
    },
    /// Stop one user.
    StopUser {
        /// User id.
        id: i64,
        /// Display name for the status message.
        username: String,
    },
    /// Suspend or resume a user.
    SuspendUser {
        /// User id.
        user_id: i64,
        /// Username.
        username: String,
        /// `suspend` or `resume`.
        action: String,
        /// Optional suspension reason.
        reason: String,
    },
    /// Soft-delete one user.
    DeleteUser {
        /// User id.
        id: i64,
        /// Username.
        username: String,
    },
    /// Request a rename maintenance job.
    RenameUser {
        /// User id.
        user_id: i64,
        /// Username.
        username: String,
        /// New username.
        new_username: String,
    },
    /// Set a user's display name.
    SetDisplayName {
        /// User id.
        user_id: i64,
        /// Username.
        username: String,
        /// Display label.
        display_name: String,
    },
    /// Set a user's optional email address.
    SetEmail {
        /// User id.
        user_id: i64,
        /// Username.
        username: String,
        /// Normalized email address; empty clears it.
        email: String,
    },
    /// Assign or clear a user's package.
    SetUserPackage {
        /// Target user id.
        user_id: i64,
        /// Target username.
        username: String,
        /// Package id, or `None` to clear.
        package_id: Option<i64>,
        /// Package name for the status message.
        package_label: String,
    },
    /// Patch per-user overrides.
    SetUserOverrides {
        /// Target user id.
        user_id: i64,
        /// Target username.
        username: String,
        /// Override patch.
        patch: OverridePatch,
        /// Clear all overrides first.
        clear_all: bool,
    },
    /// Create a package.
    AddPackage {
        /// Package fields.
        fields: packages::PackageFields,
    },
    /// Update a package.
    UpdatePackage {
        /// Package id.
        id: i64,
        /// Current package name for the message.
        name: String,
        /// Updated fields.
        fields: packages::PackageFields,
    },
    /// Remove a package.
    RemovePackage {
        /// Package id.
        id: i64,
        /// Package name.
        name: String,
    },
    /// Create a domain binding.
    AddDomain {
        /// Target user id.
        user_id: i64,
        /// Target username.
        username: String,
        /// Hostname.
        host: String,
        /// Target options.
        options: crate::control::DomainOptions,
    },
    /// Update a domain binding.
    UpdateDomain {
        /// Target user id.
        user_id: i64,
        /// Target username.
        username: String,
        /// Hostname.
        host: String,
        /// Target options.
        options: crate::control::DomainOptions,
    },
    /// Queue domain verification.
    VerifyDomain {
        /// Target user id.
        user_id: i64,
        /// Target username.
        username: String,
        /// Hostname.
        host: String,
    },
    /// Import or clear a custom certificate/key pair for a domain.
    SetCustomTls {
        /// Target user id.
        user_id: i64,
        /// Target username.
        username: String,
        /// Hostname.
        host: String,
        /// PEM certificate bundle; empty clears custom TLS.
        cert_pem: String,
        /// PEM private key; empty clears custom TLS.
        key_pem: String,
    },
    /// Remove a domain binding.
    RemoveDomain {
        /// Target user id.
        user_id: i64,
        /// Target username.
        username: String,
        /// Hostname.
        host: String,
    },
    /// Add an SSH key.
    AddKey {
        /// Target user id.
        user_id: i64,
        /// Target username.
        username: String,
        /// Key name.
        name: String,
        /// Public key line.
        public_key: String,
    },
    /// Remove an SSH key.
    RemoveKey {
        /// Target user id.
        user_id: i64,
        /// Target username.
        username: String,
        /// Key id.
        key_id: i64,
        /// Key name.
        name: String,
    },
    /// Add a database.
    AddDatabase {
        /// Target user id.
        user_id: i64,
        /// Target username.
        username: String,
        /// Database suffix.
        name: String,
        /// Whether to create a password user.
        password_user: bool,
    },
    /// Delete a database.
    RemoveDatabase {
        /// Target user id.
        user_id: i64,
        /// Target username.
        username: String,
        /// Database id.
        database_id: i64,
        /// Database name.
        name: String,
    },
    /// Enable/disable a database password user.
    SetDatabasePassword {
        /// Target user id.
        user_id: i64,
        /// Target username.
        username: String,
        /// Database id.
        database_id: i64,
        /// Database name.
        name: String,
        /// Enabled flag.
        enabled: bool,
    },
    /// Rotate a database password.
    RotateDatabasePassword {
        /// Target user id.
        user_id: i64,
        /// Target username.
        username: String,
        /// Database id.
        database_id: i64,
        /// Database name.
        name: String,
    },
    /// Reveal a database password.
    RevealDatabasePassword {
        /// Target user id.
        user_id: i64,
        /// Target username.
        username: String,
        /// Database id.
        database_id: i64,
        /// Database name.
        name: String,
    },
    /// Record backup metadata.
    AddBackup {
        /// Target user id.
        user_id: i64,
        /// Target username.
        username: String,
        /// Database id.
        database_id: i64,
        /// Backup label.
        label: String,
        /// Size in bytes.
        size_bytes: u64,
        /// Optional SHA-256.
        checksum_sha256: Option<String>,
        /// Optional status.
        status: Option<String>,
    },
    /// Remove backup metadata.
    RemoveBackup {
        /// Target user id.
        user_id: i64,
        /// Target username.
        username: String,
        /// Database id.
        database_id: i64,
        /// Database name.
        database_name: String,
        /// Backup id.
        backup_id: i64,
    },
    /// Create a full-account backup job.
    CreateAccountBackup {
        /// Target user id.
        user_id: i64,
        /// Target username.
        username: String,
    },
    /// Restore/import a full-account backup.
    RestoreAccountBackup {
        /// Target user id.
        user_id: i64,
        /// Target username.
        username: String,
        /// Existing completed backup job id, when selected.
        backup_id: Option<i64>,
        /// Relative archive path under the user's home, when supplied.
        archive_path: Option<String>,
    },
    /// Add a cron job.
    AddCronJob {
        /// Target user id.
        user_id: i64,
        /// Target username.
        username: String,
        /// Schedule.
        schedule: String,
        /// Command.
        command: String,
        /// Enabled flag.
        enabled: bool,
        /// Optional timeout seconds.
        timeout_seconds: Option<u32>,
        /// Optional memory MiB.
        memory_mb: Option<u32>,
    },
    /// Update a cron job.
    UpdateCronJob {
        /// Target user id.
        user_id: i64,
        /// Target username.
        username: String,
        /// Job id.
        job_id: i64,
        /// Optional schedule.
        schedule: Option<String>,
        /// Optional command.
        command: Option<String>,
        /// Optional enabled flag.
        enabled: Option<bool>,
        /// Optional timeout seconds.
        timeout_seconds: Option<u32>,
        /// Optional memory MiB.
        memory_mb: Option<u32>,
    },
    /// Remove a cron job.
    RemoveCronJob {
        /// Target user id.
        user_id: i64,
        /// Target username.
        username: String,
        /// Job id.
        job_id: i64,
    },
    /// Add a long-running app.
    AddApp {
        /// Target user id.
        user_id: i64,
        /// Target username.
        username: String,
        /// Validated app fields.
        fields: crate::store::AppFields,
    },
    /// Update a long-running app.
    UpdateApp {
        /// Target user id.
        user_id: i64,
        /// Target username.
        username: String,
        /// Target app id.
        app_id: i64,
        /// Validated app fields.
        fields: crate::store::AppFields,
    },
    /// Delete a long-running app.
    DeleteApp {
        /// Target user id.
        user_id: i64,
        /// Target username.
        username: String,
        /// Target app id.
        app_id: i64,
        /// App name label.
        name: String,
    },
    /// Start, stop or restart an app.
    AppAction {
        /// Target user id.
        user_id: i64,
        /// Target username.
        username: String,
        /// Target app id.
        app_id: i64,
        /// App name label.
        name: String,
        /// Action string.
        action: String,
    },
    /// Add a domain sub-path route.
    AddDomainRoute {
        /// Target user id.
        user_id: i64,
        /// Target username.
        username: String,
        /// Domain host.
        host: String,
        /// Route options.
        options: crate::control::DomainRouteOptions,
    },
    /// Delete a domain sub-path route.
    DeleteDomainRoute {
        /// Target user id.
        user_id: i64,
        /// Target username.
        username: String,
        /// Domain host.
        host: String,
        /// Route id.
        route_id: i64,
    },
}

/// Status line message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    /// Text to display.
    pub text: String,
    /// Whether the message reports a failure.
    pub error: bool,
}

impl Message {
    /// Informational message.
    pub fn info(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            error: false,
        }
    }

    /// Error message.
    pub fn error(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            error: true,
        }
    }
}

/// Complete pure UI state.
#[derive(Debug, Clone)]
pub struct TuiState {
    /// Active screen.
    pub screen: Screen,
    /// Active view role.
    pub role: TuiRole,
    /// Hosting user id shown in user-role view.
    pub role_user_id: Option<i64>,
    /// Root screen restored when leaving user-role view.
    pub root_screen: Screen,
    /// Loaded data.
    pub data: Data,
    /// Selection index per screen.
    pub selection: [usize; 9],
    /// Open modal, if any.
    pub modal: Option<Modal>,
    /// Latest action status message.
    pub message: Option<Message>,
    /// Maximum number of audit records shown on the Audit screen.
    pub audit_limit: u32,
    /// Set when the event loop should exit.
    pub should_quit: bool,
}

impl TuiState {
    /// Create state for the first render.
    pub fn new(data: Data) -> Self {
        Self {
            screen: Screen::Dashboard,
            role: TuiRole::Root,
            role_user_id: None,
            root_screen: Screen::Dashboard,
            data,
            selection: [0; 9],
            modal: None,
            message: None,
            audit_limit: 200,
            should_quit: false,
        }
    }

    /// Screens available in the active role, in tab order.
    pub fn screens(&self) -> &'static [Screen] {
        match self.role {
            TuiRole::Root => &SCREENS,
            TuiRole::User => &USER_SCREENS,
        }
    }

    /// Hosting account displayed in user-role view.
    pub fn active_user(&self) -> Option<&store::User> {
        self.role_user_id
            .and_then(|id| self.data.users.iter().find(|user| user.id == id))
    }

    /// Whether rows owned by `user_id` are visible in the active role.
    pub fn shows_user(&self, user_id: i64) -> bool {
        self.role == TuiRole::Root || self.role_user_id == Some(user_id)
    }

    /// Selected row on the active screen.
    pub fn selected(&self) -> usize {
        self.selection[self.screen.index()]
    }

    fn count_for(&self, screen: Screen) -> usize {
        let root = self.role == TuiRole::Root;
        match screen {
            Screen::Dashboard => 0,
            Screen::Users if root => self.data.users.len(),
            Screen::Packages if root => self.data.packages.len(),
            Screen::Domains => self
                .data
                .domains
                .iter()
                .filter(|domain| self.shows_user(domain.user_id))
                .count(),
            Screen::Databases => self
                .data
                .databases
                .iter()
                .filter(|row| self.shows_user(row.database.user_id))
                .count(),
            Screen::Keys => self
                .data
                .keys
                .iter()
                .filter(|row| self.shows_user(row.key.user_id))
                .count(),
            Screen::Cron => self
                .data
                .cron
                .iter()
                .filter(|row| self.shows_user(row.job.user_id))
                .count(),
            Screen::Audit if root => self.data.audit.len(),
            Screen::Jobs if root => self.data.rename_jobs().len(),
            _ => 0,
        }
    }

    /// Number of selectable rows on the active screen.
    pub fn row_count(&self) -> usize {
        self.count_for(self.screen)
    }

    /// Replace loaded data and clamp every screen selection.
    pub fn set_data(&mut self, data: Data) {
        self.data = data;
        for (index, screen) in SCREENS.iter().enumerate() {
            self.selection[index] = clamp_selection(self.selection[index], self.count_for(*screen));
        }
    }

    /// Set a status line message.
    pub fn set_message(&mut self, message: Message) {
        self.message = Some(message);
    }
}

fn clamp_selection(selection: usize, len: usize) -> usize {
    if len == 0 {
        0
    } else {
        selection.min(len - 1)
    }
}

/// Apply one key to the state, returning an effect to execute if needed.
pub fn apply_key(state: &mut TuiState, key: Key) -> Option<Effect> {
    if key == Key::CtrlC {
        state.should_quit = true;
        return None;
    }
    if let Some(modal) = state.modal.clone() {
        return apply_modal(state, modal, key);
    }
    match key {
        Key::Char('q') | Key::Esc => {
            state.should_quit = true;
            None
        }
        Key::Char('?') => {
            state.modal = Some(Modal::Help);
            None
        }
        Key::Char('r') => Some(Effect::Refresh),
        Key::Char('v') => {
            switch_role(state);
            None
        }
        Key::Char('a') => {
            if state.role == TuiRole::User {
                state.set_message(Message::info(
                    "user view is read-only; press v for the root view",
                ));
                return None;
            }
            let choices = palette_for(state.screen, &state.data, state.selected());
            if choices.is_empty() {
                state.set_message(Message::info("no actions on this screen"));
            } else {
                state.modal = Some(Modal::ActionMenu {
                    choices,
                    selected: 0,
                });
            }
            None
        }
        Key::Tab | Key::Right => {
            let screens = state.screens();
            let current = screens
                .iter()
                .position(|screen| *screen == state.screen)
                .unwrap_or(0);
            switch_screen(state, (current + 1) % screens.len());
            None
        }
        Key::BackTab | Key::Left => {
            let screens = state.screens();
            let current = screens
                .iter()
                .position(|screen| *screen == state.screen)
                .unwrap_or(0);
            let next = if current == 0 {
                screens.len() - 1
            } else {
                current - 1
            };
            switch_screen(state, next);
            None
        }
        Key::Char(character @ '1'..='9') => {
            let index = (character as u8 - b'1') as usize;
            switch_screen(state, index);
            None
        }
        Key::Up | Key::Char('k') => {
            move_selection(state, -1);
            None
        }
        Key::Down | Key::Char('j') => {
            move_selection(state, 1);
            None
        }
        Key::Home | Key::Char('g') => {
            state.selection[state.screen.index()] = 0;
            None
        }
        Key::End | Key::Char('G') => {
            let count = state.row_count();
            state.selection[state.screen.index()] = count.saturating_sub(1);
            None
        }
        Key::Char('s') if state.screen == Screen::Users => {
            let user = state.data.users.get(state.selected())?;
            let ctx = user_context(user);
            let effect = Effect::StartUser {
                id: user.id,
                username: user.username.clone(),
            };
            open_confirm(state, ActionKind::StartUser, &ctx, effect);
            None
        }
        Key::Char('x') if state.screen == Screen::Users => {
            let user = state.data.users.get(state.selected())?;
            let ctx = user_context(user);
            let effect = Effect::StopUser {
                id: user.id,
                username: user.username.clone(),
            };
            open_confirm(state, ActionKind::StopUser, &ctx, effect);
            None
        }
        Key::Char('p') if state.screen == Screen::Users => {
            let user = state.data.users.get(state.selected())?;
            open_package_picker(state, user.id, user.username.clone());
            None
        }
        _ => None,
    }
}

fn user_context(user: &store::User) -> ActionContext {
    ActionContext {
        user_id: Some(user.id),
        username: Some(user.username.clone()),
        ..ActionContext::default()
    }
}

fn open_package_picker(state: &mut TuiState, user_id: i64, username: String) {
    let selected = state
        .data
        .users
        .iter()
        .find(|user| user.id == user_id)
        .and_then(|user| user.package_id)
        .and_then(|id| {
            state
                .data
                .packages
                .iter()
                .position(|package| package.id == id)
        })
        .map_or(0, |index| index + 1);
    state.modal = Some(Modal::PackagePicker {
        user_id,
        username,
        selected,
    });
}

fn open_confirm(state: &mut TuiState, kind: ActionKind, context: &ActionContext, effect: Effect) {
    state.modal = Some(Modal::Confirm {
        prompt: confirm_prompt(kind, context),
        effect: Box::new(effect),
    });
}

fn start_action(state: &mut TuiState, choice: ActionChoice) -> Option<Effect> {
    if choice.kind == ActionKind::SetUserPackage {
        let user_id = choice.context.user_id?;
        let username = choice
            .context
            .username
            .unwrap_or_else(|| state.data.username(user_id));
        open_package_picker(state, user_id, username);
        return None;
    }
    let form = build_form(choice.kind, choice.context, &state.data);
    if form.fields.is_empty() {
        match parse_form(&form, &state.data) {
            Ok(effect) => {
                if choice.kind.requires_confirm() {
                    open_confirm(state, choice.kind, &form.context, effect);
                    None
                } else {
                    state.modal = None;
                    Some(effect)
                }
            }
            Err(error) => {
                state.modal = None;
                state.set_message(Message::error(error));
                None
            }
        }
    } else {
        state.modal = Some(Modal::Form(form));
        None
    }
}

fn switch_screen(state: &mut TuiState, index: usize) {
    let screens = state.screens();
    let index = index.min(screens.len() - 1);
    state.screen = screens[index];
    state.message = None;
}

fn role_target_user_id(state: &TuiState) -> Option<i64> {
    match state.screen {
        Screen::Users => state.data.users.get(state.selected()).map(|user| user.id),
        Screen::Domains => state
            .data
            .domains
            .get(state.selected())
            .map(|domain| domain.user_id),
        Screen::Databases => state
            .data
            .databases
            .get(state.selected())
            .map(|row| row.database.user_id),
        Screen::Keys => state
            .data
            .keys
            .get(state.selected())
            .map(|row| row.key.user_id),
        Screen::Cron => state
            .data
            .cron
            .get(state.selected())
            .map(|row| row.job.user_id),
        _ => state
            .role_user_id
            .or_else(|| state.data.users.first().map(|user| user.id)),
    }
}

fn switch_role(state: &mut TuiState) {
    match state.role {
        TuiRole::Root => {
            let Some(user_id) = role_target_user_id(state) else {
                state.set_message(Message::error("no hosting user available"));
                return;
            };
            state.root_screen = state.screen;
            state.role = TuiRole::User;
            state.role_user_id = Some(user_id);
            state.screen = Screen::Dashboard;
            state.message = Some(Message::info(format!(
                "viewing user {}",
                state.data.username(user_id)
            )));
        }
        TuiRole::User => {
            state.role = TuiRole::Root;
            state.screen = state.root_screen;
            state.message = Some(Message::info("viewing root"));
        }
    }
}

fn move_selection(state: &mut TuiState, delta: i32) {
    let count = state.row_count();
    if count == 0 {
        state.selection[state.screen.index()] = 0;
        return;
    }
    let current = clamp_selection(state.selection[state.screen.index()], count);
    let next = if delta < 0 {
        current.saturating_sub(delta.unsigned_abs() as usize)
    } else {
        current.saturating_add(delta as usize).min(count - 1)
    };
    state.selection[state.screen.index()] = next;
}

fn apply_modal(state: &mut TuiState, modal: Modal, key: Key) -> Option<Effect> {
    match modal {
        Modal::Help => {
            if matches!(key, Key::Esc | Key::Enter | Key::Char('?') | Key::Char('q')) {
                state.modal = None;
            }
            None
        }
        Modal::Confirm { prompt, effect } => {
            let _ = prompt;
            match key {
                Key::Char('y') | Key::Char('Y') => {
                    state.modal = None;
                    Some(*effect)
                }
                Key::Char('n') | Key::Char('N') | Key::Esc => {
                    state.modal = None;
                    state.set_message(Message::info("cancelled"));
                    None
                }
                _ => None,
            }
        }
        Modal::ActionMenu { choices, selected } => apply_action_menu(state, choices, selected, key),
        Modal::Form(form) => apply_form(state, form, key),
        Modal::PackagePicker {
            user_id,
            username,
            selected,
        } => {
            let count = state.data.packages.len() + 1;
            match key {
                Key::Up | Key::Char('k') => {
                    update_picker(state, user_id, username, selected.saturating_sub(1));
                    None
                }
                Key::Down | Key::Char('j') => {
                    update_picker(state, user_id, username, (selected + 1).min(count - 1));
                    None
                }
                Key::Enter => {
                    state.modal = None;
                    if selected == 0 {
                        Some(Effect::SetUserPackage {
                            user_id,
                            username,
                            package_id: None,
                            package_label: "none".to_string(),
                        })
                    } else {
                        let package = state.data.packages.get(selected - 1)?;
                        Some(Effect::SetUserPackage {
                            user_id,
                            username,
                            package_id: Some(package.id),
                            package_label: package.name.clone(),
                        })
                    }
                }
                Key::Esc | Key::Char('q') => {
                    state.modal = None;
                    state.set_message(Message::info("cancelled"));
                    None
                }
                _ => None,
            }
        }
    }
}

fn apply_action_menu(
    state: &mut TuiState,
    choices: Vec<ActionChoice>,
    selected: usize,
    key: Key,
) -> Option<Effect> {
    let count = choices.len();
    match key {
        Key::Up | Key::Char('k') => {
            let next = selected.saturating_sub(1);
            state.modal = Some(Modal::ActionMenu {
                choices,
                selected: next,
            });
            None
        }
        Key::Down | Key::Char('j') => {
            let next = if count == 0 {
                0
            } else {
                (selected + 1).min(count - 1)
            };
            state.modal = Some(Modal::ActionMenu {
                choices,
                selected: next,
            });
            None
        }
        Key::Esc | Key::Char('q') => {
            state.modal = None;
            state.set_message(Message::info("cancelled"));
            None
        }
        Key::Enter => {
            let Some(choice) = choices.get(selected).cloned() else {
                state.modal = None;
                return None;
            };
            state.modal = None;
            start_action(state, choice)
        }
        _ => None,
    }
}

fn apply_form(state: &mut TuiState, mut form: FormState, key: Key) -> Option<Effect> {
    let count = form.fields.len();
    match key {
        Key::Esc => {
            state.modal = None;
            state.set_message(Message::info("cancelled"));
            None
        }
        Key::Tab | Key::Down => {
            if count > 0 {
                form.selected = (form.selected + 1) % count;
            }
            state.modal = Some(Modal::Form(form));
            None
        }
        Key::BackTab | Key::Up => {
            if count > 0 {
                form.selected = if form.selected == 0 {
                    count - 1
                } else {
                    form.selected - 1
                };
            }
            state.modal = Some(Modal::Form(form));
            None
        }
        Key::Backspace => {
            if let Some(field) = form.selected_field_mut() {
                field.value.pop();
            }
            form.error = None;
            state.modal = Some(Modal::Form(form));
            None
        }
        Key::Char(' ') => {
            if let Some(field) = form.selected_field_mut() {
                if field.kind == FieldKind::Bool {
                    field.value = if field.value == "true" {
                        "false".to_string()
                    } else {
                        "true".to_string()
                    };
                } else {
                    field.value.push(' ');
                }
            }
            form.error = None;
            state.modal = Some(Modal::Form(form));
            None
        }
        Key::Char(character) if !character.is_control() => {
            if let Some(field) = form.selected_field_mut() {
                field.value.push(character);
            }
            form.error = None;
            state.modal = Some(Modal::Form(form));
            None
        }
        Key::Enter => match parse_form(&form, &state.data) {
            Ok(effect) => {
                if form.kind.requires_confirm() {
                    open_confirm(state, form.kind, &form.context, effect);
                    None
                } else {
                    state.modal = None;
                    Some(effect)
                }
            }
            Err(error) => {
                form.error = Some(error);
                state.modal = Some(Modal::Form(form));
                None
            }
        },
        _ => None,
    }
}

fn update_picker(state: &mut TuiState, user_id: i64, username: String, selected: usize) {
    state.modal = Some(Modal::PackagePicker {
        user_id,
        username,
        selected,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() -> Data {
        let package = packages::Package {
            id: 7,
            name: "starter".to_string(),
            quota_mb: 1024,
            quota_inodes: 0,
            bandwidth_mb: 0,
            cpu_quota_percent: 0,
            memory_limit_mb: 0,
            io_weight: 0,
            max_processes: 0,
            bandwidth_rate_kbps: 0,
            max_domains: 5,
            max_databases: 5,
            max_ssh_keys: 5,
            max_cron_jobs: 5,
            sftp_enabled: true,
            webdav_enabled: true,
            ssh_shell_enabled: false,
            php_enabled: true,
            php_mode: "shared".to_string(),
            max_apps: 0,
            cron_enabled: true,
            default_php: "8.2".to_string(),
            created_at: 1,
            updated_at: 1,
        };
        Data {
            users: vec![
                store::User {
                    id: 30_000,
                    username: "alice".to_string(),
                    display_name: String::new(),
                    email: String::new(),
                    role: "user".to_string(),
                    disabled: false,
                    root: "/home/alice".to_string(),
                    php: "8.2".to_string(),
                    state: "stopped".to_string(),
                    quota_mb: 1024,
                    quota_inodes: 0,
                    deleted_at: None,
                    suspended_at: None,
                    suspended_reason: String::new(),
                    created_at: 1,
                    package_id: Some(7),
                },
                store::User {
                    id: 30_001,
                    username: "bob".to_string(),
                    display_name: String::new(),
                    email: String::new(),
                    role: "user".to_string(),
                    disabled: false,
                    root: "/home/bob".to_string(),
                    php: "8.2".to_string(),
                    state: "running".to_string(),
                    quota_mb: 0,
                    quota_inodes: 0,
                    deleted_at: None,
                    suspended_at: None,
                    suspended_reason: String::new(),
                    created_at: 1,
                    package_id: None,
                },
            ],
            packages: vec![package],
            php_versions: vec!["8.2".to_string(), "8.3".to_string()],
            ..Data::default()
        }
    }

    fn rich_data() -> Data {
        let mut data = data();
        data.domains.push(store::Domain {
            host: "shop.example.com".to_string(),
            user_id: 30_000,
            web_path: "public_html".to_string(),
            php: "8.2".to_string(),
            target_kind: "php".to_string(),
            php_settings_json: "{}".to_string(),
            php_extensions_json: "[]".to_string(),
            spa_fallback: false,
            app_id: None,
            target_port: None,
            token: "a".repeat(64),
            status: "pending".to_string(),
            verified_at: None,
            checked_at: None,
            failed_at: None,
            tls_mode: "off".to_string(),
            tls_source: "acme".to_string(),
            tls_status: "disabled".to_string(),
            tls_expires_at: None,
            tls_checked_at: None,
            tls_error: String::new(),
        });
        data.databases.push(DatabaseRow {
            username: "alice".to_string(),
            database: store::UserDatabase {
                id: 3,
                user_id: 30_000,
                name: "alice_shop".to_string(),
                state: "active".to_string(),
                created_at: 1,
                password_user: true,
                password_version: 1,
                password_rotated_at: Some(1),
            },
        });
        data.keys.push(KeyRow {
            username: "alice".to_string(),
            key: store::UserKey {
                id: 4,
                user_id: 30_000,
                name: "laptop".to_string(),
                public_key: "ssh-ed25519 AAAA".to_string(),
                fingerprint: "SHA256:abc".to_string(),
                created_at: 1,
            },
        });
        data.cron.push(CronRow {
            username: "alice".to_string(),
            job: store::CronJob {
                id: 5,
                user_id: 30_000,
                schedule: "*/5 * * * *".to_string(),
                command: "echo hi".to_string(),
                enabled: true,
                timeout_seconds: 60,
                memory_mb: 128,
                created_at: 1,
                updated_at: 1,
            },
        });
        data.backups.push(DatabaseBackupRow {
            username: "alice".to_string(),
            database_id: 3,
            backup: store::DatabaseBackup {
                id: 9,
                database_id: 3,
                user_id: 30_000,
                label: "nightly".to_string(),
                size_bytes: 1,
                checksum_sha256: "a".repeat(64),
                status: "verified".to_string(),
                created_at: 1,
                completed_at: Some(1),
            },
        });
        data
    }

    #[test]
    #[allow(clippy::cognitive_complexity)]
    fn every_screen_palette_opens_and_each_action_is_reachable_by_key() {
        let data = rich_data();
        let mut seen: Vec<ActionKind> = Vec::new();
        for screen in SCREENS {
            let state = TuiState::new(data.clone());
            let choices = palette_for(screen, &state.data, 0);
            let mut state = TuiState::new(data.clone());
            state.screen = screen;
            apply_key(&mut state, Key::Char('a'));
            if choices.is_empty() {
                assert_eq!(state.modal, None);
                assert_eq!(
                    state.message.as_ref().map(|message| message.text.as_str()),
                    Some("no actions on this screen")
                );
                continue;
            }
            match &state.modal {
                Some(Modal::ActionMenu {
                    choices: opened,
                    selected,
                }) => {
                    assert_eq!(*selected, 0);
                    assert_eq!(opened, &choices);
                }
                other => panic!("{screen:?}: unexpected modal {other:?}"),
            }

            for (index, choice) in choices.iter().enumerate() {
                let mut state = TuiState::new(data.clone());
                state.screen = screen;
                apply_key(&mut state, Key::Char('a'));
                for _ in 0..index {
                    apply_key(&mut state, Key::Down);
                }
                match &state.modal {
                    Some(Modal::ActionMenu { selected, .. }) => {
                        assert_eq!(*selected, index, "{screen:?} {:?}", choice.kind);
                    }
                    other => panic!("{screen:?} {:?}: menu closed: {other:?}", choice.kind),
                }
                let effect = apply_key(&mut state, Key::Enter);
                let fields = crate::tui::actions::spec(choice.kind).form_fields;
                if choice.kind == ActionKind::SetUserPackage {
                    assert!(
                        matches!(state.modal, Some(Modal::PackagePicker { .. })),
                        "{screen:?}: package picker for {:?}",
                        choice.kind
                    );
                } else if !fields.is_empty() {
                    match &state.modal {
                        Some(Modal::Form(form)) => {
                            assert_eq!(form.kind, choice.kind, "{screen:?}");
                            let keys: Vec<&str> =
                                form.fields.iter().map(|field| field.key).collect();
                            assert_eq!(keys, fields, "{screen:?} {:?}", choice.kind);
                        }
                        other => {
                            panic!("{screen:?} {:?}: expected form, got {other:?}", choice.kind)
                        }
                    }
                    assert!(effect.is_none());
                } else if choice.kind.requires_confirm() {
                    match &state.modal {
                        Some(Modal::Confirm { .. }) => {}
                        other => panic!(
                            "{screen:?} {:?}: expected confirmation, got {other:?}",
                            choice.kind
                        ),
                    }
                    assert!(effect.is_none());
                } else {
                    assert!(
                        effect.is_some(),
                        "{screen:?} {:?}: expected direct effect (modal {:?})",
                        choice.kind,
                        state.modal
                    );
                    assert_eq!(state.modal, None);
                }
                if !seen.contains(&choice.kind) {
                    seen.push(choice.kind);
                }
            }
        }
        for kind in crate::tui::actions::ALL_ACTION_KINDS {
            assert!(seen.contains(&kind), "no palette reached {kind:?}");
        }
        assert_eq!(seen.len(), crate::tui::actions::ALL_ACTION_KINDS.len());
    }

    #[test]
    fn screens_navigate_and_selection_clamps() {
        let mut state = TuiState::new(data());
        apply_key(&mut state, Key::Tab);
        assert_eq!(state.screen, Screen::Users);
        apply_key(&mut state, Key::Down);
        assert_eq!(state.selected(), 1);
        apply_key(&mut state, Key::Down);
        assert_eq!(state.selected(), 1);
        apply_key(&mut state, Key::Up);
        assert_eq!(state.selected(), 0);
        apply_key(&mut state, Key::BackTab);
        assert_eq!(state.screen, Screen::Dashboard);
        apply_key(&mut state, Key::Left);
        assert_eq!(state.screen, Screen::Jobs);
        apply_key(&mut state, Key::Char('3'));
        assert_eq!(state.screen, Screen::Packages);
        apply_key(&mut state, Key::End);
        assert_eq!(state.selected(), 0);
        let mut smaller = data();
        smaller.users.pop();
        state.set_data(smaller);
        assert_eq!(state.selection[Screen::Users.index()], 0);
    }

    #[test]
    fn role_switch_scopes_user_view_and_returns_to_root() {
        let mut state = TuiState::new(rich_data());
        state.screen = Screen::Users;
        apply_key(&mut state, Key::Char('v'));
        assert_eq!(state.role, TuiRole::User);
        assert_eq!(state.role_user_id, Some(30_000));
        assert_eq!(state.screen, Screen::Dashboard);
        assert_eq!(state.screens(), &USER_SCREENS);
        apply_key(&mut state, Key::Char('2'));
        assert_eq!(state.screen, Screen::Domains);
        assert_eq!(state.row_count(), 1);
        apply_key(&mut state, Key::Char('a'));
        assert_eq!(state.modal, None);
        assert!(state
            .message
            .as_ref()
            .is_some_and(|message| message.text.contains("read-only")));
        apply_key(&mut state, Key::Char('v'));
        assert_eq!(state.role, TuiRole::Root);
        assert_eq!(state.screen, Screen::Users);
        state.selection[Screen::Users.index()] = 1;
        apply_key(&mut state, Key::Char('v'));
        assert_eq!(state.role_user_id, Some(30_001));
        apply_key(&mut state, Key::Char('2'));
        assert_eq!(state.screen, Screen::Domains);
        assert_eq!(state.row_count(), 0);
    }

    #[test]
    fn help_modal_opens_and_closes() {
        let mut state = TuiState::new(data());
        apply_key(&mut state, Key::Char('?'));
        assert_eq!(state.modal, Some(Modal::Help));
        apply_key(&mut state, Key::Down);
        assert_eq!(state.modal, Some(Modal::Help));
        apply_key(&mut state, Key::Esc);
        assert_eq!(state.modal, None);
        assert!(!state.should_quit);
        apply_key(&mut state, Key::Char('q'));
        assert!(state.should_quit);
    }

    #[test]
    fn refresh_and_ctrl_c_effects() {
        let mut state = TuiState::new(data());
        assert_eq!(apply_key(&mut state, Key::Char('r')), Some(Effect::Refresh));
        apply_key(&mut state, Key::CtrlC);
        assert!(state.should_quit);
    }

    #[test]
    fn user_actions_require_confirmation() {
        let mut state = TuiState::new(data());
        apply_key(&mut state, Key::Char('2'));
        apply_key(&mut state, Key::Char('s'));
        match state.modal.clone() {
            Some(Modal::Confirm { prompt, effect }) => {
                assert!(prompt.contains("Start user"));
                assert_eq!(
                    *effect,
                    Effect::StartUser {
                        id: 30_000,
                        username: "alice".to_string(),
                    }
                );
            }
            other => panic!("unexpected modal: {other:?}"),
        }
        apply_key(&mut state, Key::Char('n'));
        assert_eq!(state.modal, None);
        assert_eq!(state.message, Some(Message::info("cancelled")));

        apply_key(&mut state, Key::Char('x'));
        let effect = apply_key(&mut state, Key::Char('y'));
        assert_eq!(
            effect,
            Some(Effect::StopUser {
                id: 30_000,
                username: "alice".to_string(),
            })
        );
        assert_eq!(state.modal, None);
    }

    #[test]
    fn package_picker_clears_or_assigns() {
        let mut state = TuiState::new(data());
        apply_key(&mut state, Key::Char('2'));
        apply_key(&mut state, Key::Char('p'));
        assert_eq!(
            state.modal,
            Some(Modal::PackagePicker {
                user_id: 30_000,
                username: "alice".to_string(),
                selected: 1,
            })
        );
        apply_key(&mut state, Key::Up);
        let clear = apply_key(&mut state, Key::Enter);
        assert_eq!(
            clear,
            Some(Effect::SetUserPackage {
                user_id: 30_000,
                username: "alice".to_string(),
                package_id: None,
                package_label: "none".to_string(),
            })
        );

        apply_key(&mut state, Key::Char('p'));
        apply_key(&mut state, Key::Down);
        let assign = apply_key(&mut state, Key::Enter);
        assert_eq!(
            assign,
            Some(Effect::SetUserPackage {
                user_id: 30_000,
                username: "alice".to_string(),
                package_id: Some(7),
                package_label: "starter".to_string(),
            })
        );
    }

    #[test]
    fn action_palette_opens_and_forms_edit_fields() {
        let mut state = TuiState::new(data());
        apply_key(&mut state, Key::Char('2'));
        apply_key(&mut state, Key::Char('a'));
        match &state.modal {
            Some(Modal::ActionMenu { choices, selected }) => {
                assert_eq!(*selected, 0);
                assert_eq!(choices[0].kind, ActionKind::AddUser);
                assert!(choices.iter().any(|c| c.kind == ActionKind::SetUserRole));
            }
            other => panic!("unexpected modal: {other:?}"),
        }
        // Select Add user (first) and fill required fields.
        apply_key(&mut state, Key::Enter);
        let form = match &state.modal {
            Some(Modal::Form(form)) => form.clone(),
            other => panic!("unexpected modal: {other:?}"),
        };
        assert_eq!(form.kind, ActionKind::AddUser);
        assert_eq!(form.fields[0].key, "username");
        // Type username, move to display_name, email, then password.
        for c in "carol".chars() {
            apply_key(&mut state, Key::Char(c));
        }
        apply_key(&mut state, Key::Tab);
        apply_key(&mut state, Key::Tab);
        apply_key(&mut state, Key::Tab);
        for c in "correct horse battery".chars() {
            apply_key(&mut state, Key::Char(c));
        }
        apply_key(&mut state, Key::Enter);
        // Reopen and submit cleanly.
        let mut state = TuiState::new(data());
        apply_key(&mut state, Key::Char('2'));
        apply_key(&mut state, Key::Char('a'));
        apply_key(&mut state, Key::Enter);
        for c in "carol".chars() {
            apply_key(&mut state, Key::Char(c));
        }
        apply_key(&mut state, Key::Tab);
        apply_key(&mut state, Key::Tab);
        apply_key(&mut state, Key::Tab);
        for c in "correct horse battery".chars() {
            apply_key(&mut state, Key::Char(c));
        }
        let effect = apply_key(&mut state, Key::Enter);
        match effect {
            Some(Effect::AddUser {
                username, password, ..
            }) => {
                assert_eq!(username, "carol");
                assert_eq!(password, "correct horse battery");
            }
            other => panic!("unexpected effect: {other:?}"),
        }
        assert_eq!(state.modal, None);
    }

    #[test]
    fn bool_toggle_and_audit_limit_form_transitions() {
        let mut state = TuiState::new(data());
        state.screen = Screen::Users;
        apply_key(&mut state, Key::Char('a'));
        // Users palette: Add user, Add app, Set password, Enable/disable...
        apply_key(&mut state, Key::Down);
        apply_key(&mut state, Key::Down);
        apply_key(&mut state, Key::Down);
        apply_key(&mut state, Key::Enter);
        let form = match &state.modal {
            Some(Modal::Form(form)) => form.clone(),
            other => panic!("unexpected modal: {other:?}"),
        };
        assert_eq!(form.kind, ActionKind::SetUserDisabled);
        assert_eq!(form.fields[0].value, "false");
        apply_key(&mut state, Key::Char(' '));
        let form = match &state.modal {
            Some(Modal::Form(form)) => form.clone(),
            other => panic!("unexpected modal: {other:?}"),
        };
        assert_eq!(form.fields[0].value, "true");
        let effect = apply_key(&mut state, Key::Enter);
        assert_eq!(
            effect,
            Some(Effect::SetUserDisabled {
                user_id: 30_000,
                username: "alice".to_string(),
                disabled: true,
            })
        );

        let mut state = TuiState::new(data());
        state.screen = Screen::Audit;
        apply_key(&mut state, Key::Char('a'));
        apply_key(&mut state, Key::Enter);
        match &state.modal {
            Some(Modal::Form(form)) => {
                assert_eq!(form.kind, ActionKind::SetAuditLimit);
                assert_eq!(form.fields[0].value, "200");
            }
            other => panic!("unexpected modal: {other:?}"),
        }
        let effect = apply_key(&mut state, Key::Enter);
        assert_eq!(effect, Some(Effect::SetAuditLimit { limit: 200 }));
    }

    #[test]
    fn form_validation_keeps_modal_open_and_destructive_action_confirms() {
        let mut state = TuiState::new(data());
        state.screen = Screen::Packages;
        apply_key(&mut state, Key::Char('a'));
        // Down to Update package, open form, submit valid prefilled values.
        apply_key(&mut state, Key::Down);
        apply_key(&mut state, Key::Enter);
        assert!(matches!(state.modal, Some(Modal::Form(_))));
        let effect = apply_key(&mut state, Key::Enter);
        assert!(matches!(effect, Some(Effect::UpdatePackage { id: 7, .. })));

        // Removal requires confirmation.
        apply_key(&mut state, Key::Char('a'));
        apply_key(&mut state, Key::Down);
        apply_key(&mut state, Key::Down);
        assert_eq!(apply_key(&mut state, Key::Enter), None);
        assert!(matches!(state.modal, Some(Modal::Confirm { .. })));
        let effect = apply_key(&mut state, Key::Char('y'));
        assert_eq!(
            effect,
            Some(Effect::RemovePackage {
                id: 7,
                name: "starter".to_string(),
            })
        );

        // Invalid override form stays open and records the error.
        state.screen = Screen::Users;
        apply_key(&mut state, Key::Char('a'));
        for _ in 0..13 {
            apply_key(&mut state, Key::Down);
        }
        apply_key(&mut state, Key::Enter);
        match &state.modal {
            Some(Modal::Form(form)) => assert_eq!(form.kind, ActionKind::SetUserOverrides),
            other => panic!("unexpected modal: {other:?}"),
        }
        assert_eq!(apply_key(&mut state, Key::Enter), None);
        match &state.modal {
            Some(Modal::Form(form)) => assert!(form.error.is_some()),
            other => panic!("unexpected modal: {other:?}"),
        }
    }

    #[test]
    fn action_forms_prefill_and_parse_domain_database_cron_actions() {
        let mut state = TuiState::new(data());
        // Domain add form fields are prefilled and parse.
        state.data.domains.push(store::Domain {
            host: "shop.example.com".to_string(),
            user_id: 30_000,
            web_path: "public_html".to_string(),
            php: "8.52".to_string(),
            target_kind: "php".to_string(),
            php_settings_json: "{}".to_string(),
            php_extensions_json: "[]".to_string(),
            spa_fallback: false,
            app_id: None,
            target_port: None,
            token: "a".repeat(64),
            status: "pending".to_string(),
            verified_at: None,
            checked_at: None,
            failed_at: None,
            tls_mode: "off".to_string(),
            tls_source: "acme".to_string(),
            tls_status: "disabled".to_string(),
            tls_expires_at: None,
            tls_checked_at: None,
            tls_error: String::new(),
        });
        state.screen = Screen::Domains;
        apply_key(&mut state, Key::Char('a'));
        apply_key(&mut state, Key::Enter);
        let form = match &state.modal {
            Some(Modal::Form(form)) => form.clone(),
            other => panic!("unexpected modal: {other:?}"),
        };
        assert_eq!(form.kind, ActionKind::AddDomain);
        assert_eq!(form.value("user_id"), "alice");
        assert_eq!(form.value("web_path"), "public_html");
        // Move from prefilled user_id to host and fill it before submitting.
        apply_key(&mut state, Key::Tab);
        for c in "new.example.com".chars() {
            apply_key(&mut state, Key::Char(c));
        }
        let effect = apply_key(&mut state, Key::Enter);
        assert!(matches!(effect, Some(Effect::AddDomain { .. })));

        // Database backup add parses optional fields.
        state.data.databases.push(super::DatabaseRow {
            username: "alice".to_string(),
            database: store::UserDatabase {
                id: 3,
                user_id: 30_000,
                name: "alice_shop".to_string(),
                state: "active".to_string(),
                created_at: 1,
                password_user: true,
                password_version: 1,
                password_rotated_at: None,
            },
        });
        state.screen = Screen::Databases;
        apply_key(&mut state, Key::Char('a'));
        // AddDatabase is index 0; move to AddBackup: after AddDatabase, 6 actions: remove,setpw,rotate,reveal,addbackup
        for _ in 0..5 {
            apply_key(&mut state, Key::Down);
        }
        apply_key(&mut state, Key::Enter);
        match &state.modal {
            Some(Modal::Form(form)) => assert_eq!(form.kind, ActionKind::AddBackup),
            other => panic!("unexpected modal: {other:?}"),
        }
        for c in "nightly".chars() {
            apply_key(&mut state, Key::Char(c));
        }
        let effect = apply_key(&mut state, Key::Enter);
        match effect {
            Some(Effect::AddBackup {
                label, size_bytes, ..
            }) => {
                assert_eq!(label, "nightly");
                assert_eq!(size_bytes, 0);
            }
            other => panic!("unexpected effect: {other:?}"),
        }
    }
}
