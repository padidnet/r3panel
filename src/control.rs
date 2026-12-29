//! Hosting-user mutations shared by the CLI and HTTP API.
//!
//! HTTP authorization, CSRF, idempotency and JSON stay at the edges. These
//! functions own validation, state changes, queueing, re-reads and audit rows,
//! so the two front ends cannot drift.

use std::fmt;
use std::io;

use crate::{
    accounts, apps, auth, backups, config, cron, databases, domains, hosting, keys, names,
    os_password, packages, php, queue, quota, secrets, store, tls, token, tokens, totp, update_job,
};

/// User lifecycle operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UserAction {
    /// Provision or restart.
    Start,
    /// Stop web requests and cron; SFTP, Dufs and databases remain.
    Stop,
    /// Soft-delete and queue purge.
    Delete,
}

impl UserAction {
    fn state(self) -> hosting::State {
        match self {
            Self::Start => hosting::State::Starting,
            Self::Stop => hosting::State::Stopping,
            Self::Delete => hosting::State::Deleting,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Stop => "stop",
            Self::Delete => "delete",
        }
    }
}

/// A control-plane failure.
#[derive(Debug)]
pub enum ControlError {
    /// Hosting validation failed.
    Hosting(hosting::HostingError),
    /// Domain validation failed.
    Domain(domains::DomainError),
    /// Backup archive validation failed.
    Backup(backups::BackupError),
    /// Database name validation failed.
    Database(databases::DatabaseError),
    /// SSH key validation failed.
    Key(keys::KeyError),
    /// Cron validation failed.
    Cron(cron::CronError),
    /// Quota validation failed.
    Quota(quota::QuotaError),
    /// SQLite failed.
    Store(store::StoreError),
    /// Audit failed.
    Accounts(accounts::AccountError),
    /// Queue or token I/O failed.
    Io(io::Error),
    /// User disappeared.
    MissingUser(i64),
    /// Domain disappeared.
    MissingDomain(String),
    /// Key disappeared.
    MissingKey(i64),
    /// Database disappeared.
    MissingDatabase(i64),
    /// Database backup metadata disappeared.
    MissingBackup(i64),
    /// The database password user is not enabled.
    DatabasePasswordDisabled(i64),
    /// The database password secret is missing.
    MissingSecret(i64),
    /// Secret storage failed.
    Secret(secrets::SecretError),
    /// Cron job disappeared.
    MissingCron(i64),
    /// Rename conflicts with the current lifecycle or resource state.
    RenameConflict(String),
    /// Rename request is invalid.
    RenameInvalid(String),
    /// Password validation failed.
    InvalidPassword(String),
    /// Password hashing failed.
    Crypto(String),
    /// OS password handoff failed.
    OsPassword(os_password::OsPasswordError),
    /// Package validation failed.
    Package(packages::PackageError),
    /// A hostname/domain/etc. disappeared.
    MissingPackage(i64),
    /// A package-defined count/resource limit was reached.
    PackageLimit(String),
    /// A role value was not `root` or `user`.
    InvalidRole(String),
    /// API token validation failed.
    Token(tokens::TokenError),
    /// No such API token for this user.
    MissingToken(i64),
    /// Another update job is already pending or running.
    UpdateConflict(String),
    /// Update job input or state is invalid.
    UpdateInvalid(String),
    /// App validation failed.
    App(apps::AppError),
    /// PHP settings/extension policy failed.
    Php(php::PhpError),
    /// No such app for this user.
    MissingApp(i64),
    /// No such domain route.
    MissingRoute(i64),
    /// App is still referenced by a domain or sub-path route.
    AppInUse(i64),
    /// TOTP enrollment or verification failed.
    Totp(String),
    /// A package feature gate rejects the requested mutation.
    Feature(String),
    /// A tenant file operation was rejected or failed.
    File(String),
    /// A PHP-FPM test/reload operation failed.
    PhpRuntime(String),
}

impl fmt::Display for ControlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Hosting(error) => write!(f, "{error}"),
            Self::Domain(error) => write!(f, "{error}"),
            Self::Backup(error) => write!(f, "{error}"),
            Self::Database(error) => write!(f, "{error}"),
            Self::Key(error) => write!(f, "{error}"),
            Self::Cron(error) => write!(f, "{error}"),
            Self::Quota(error) => write!(f, "{error}"),
            Self::Store(error) => write!(f, "{error}"),
            Self::Accounts(error) => write!(f, "{error}"),
            Self::Io(error) => write!(f, "{error}"),
            Self::MissingUser(id) => write!(f, "user {id} does not exist"),
            Self::MissingDomain(host) => write!(f, "domain {host} does not exist"),
            Self::MissingKey(id) => write!(f, "key {id} does not exist"),
            Self::MissingDatabase(id) => write!(f, "database {id} does not exist"),
            Self::MissingBackup(id) => write!(f, "database backup {id} does not exist"),
            Self::DatabasePasswordDisabled(id) => {
                write!(f, "database {id} password user is not enabled")
            }
            Self::MissingSecret(id) => write!(f, "database {id} secret is missing"),
            Self::Secret(error) => write!(f, "{error}"),
            Self::MissingCron(id) => write!(f, "cron job {id} does not exist"),
            Self::RenameConflict(message) | Self::RenameInvalid(message) => write!(f, "{message}"),
            Self::InvalidPassword(message) => write!(f, "{message}"),
            Self::Crypto(message) => write!(f, "{message}"),
            Self::OsPassword(error) => write!(f, "{error}"),
            Self::Package(error) => write!(f, "{error}"),
            Self::MissingPackage(id) => write!(f, "package {id} does not exist"),
            Self::PackageLimit(message) => write!(f, "{message}"),
            Self::InvalidRole(message) => write!(f, "{message}"),
            Self::Token(error) => write!(f, "{error}"),
            Self::MissingToken(id) => write!(f, "API token {id} does not exist"),
            Self::UpdateConflict(message) | Self::UpdateInvalid(message) => write!(f, "{message}"),
            Self::App(error) => write!(f, "{error}"),
            Self::Php(error) => write!(f, "{error}"),
            Self::MissingApp(id) => write!(f, "app {id} does not exist"),
            Self::MissingRoute(id) => write!(f, "domain route {id} does not exist"),
            Self::AppInUse(id) => write!(f, "app {id} is still referenced by a domain or route"),
            Self::Totp(message) => write!(f, "{message}"),
            Self::Feature(message) => write!(f, "{message}"),
            Self::File(message) => write!(f, "{message}"),
            Self::PhpRuntime(message) => write!(f, "{message}"),
        }
    }
}

impl std::error::Error for ControlError {}

impl From<hosting::HostingError> for ControlError {
    fn from(error: hosting::HostingError) -> Self {
        Self::Hosting(error)
    }
}

impl From<domains::DomainError> for ControlError {
    fn from(error: domains::DomainError) -> Self {
        Self::Domain(error)
    }
}

impl From<backups::BackupError> for ControlError {
    fn from(error: backups::BackupError) -> Self {
        Self::Backup(error)
    }
}

impl From<databases::DatabaseError> for ControlError {
    fn from(error: databases::DatabaseError) -> Self {
        Self::Database(error)
    }
}

impl From<keys::KeyError> for ControlError {
    fn from(error: keys::KeyError) -> Self {
        Self::Key(error)
    }
}

impl From<cron::CronError> for ControlError {
    fn from(error: cron::CronError) -> Self {
        Self::Cron(error)
    }
}

impl From<quota::QuotaError> for ControlError {
    fn from(error: quota::QuotaError) -> Self {
        Self::Quota(error)
    }
}

impl From<store::StoreError> for ControlError {
    fn from(error: store::StoreError) -> Self {
        Self::Store(error)
    }
}

impl From<accounts::AccountError> for ControlError {
    fn from(error: accounts::AccountError) -> Self {
        Self::Accounts(error)
    }
}

impl From<io::Error> for ControlError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<secrets::SecretError> for ControlError {
    fn from(error: secrets::SecretError) -> Self {
        Self::Secret(error)
    }
}

impl From<os_password::OsPasswordError> for ControlError {
    fn from(error: os_password::OsPasswordError) -> Self {
        Self::OsPassword(error)
    }
}

impl From<packages::PackageError> for ControlError {
    fn from(error: packages::PackageError) -> Self {
        Self::Package(error)
    }
}

impl From<tokens::TokenError> for ControlError {
    fn from(error: tokens::TokenError) -> Self {
        Self::Token(error)
    }
}

impl From<apps::AppError> for ControlError {
    fn from(error: apps::AppError) -> Self {
        Self::App(error)
    }
}

impl From<php::PhpError> for ControlError {
    fn from(error: php::PhpError) -> Self {
        Self::Php(error)
    }
}

/// Create and queue a hosting user.
#[allow(clippy::too_many_arguments)]
pub fn create_user(
    store: &mut store::Store,
    config: &config::Config,
    new: &store::NewUser,
    password_hash: &str,
    password: &str,
    allow_weak_password: bool,
    package_id: Option<i64>,
    overrides: &packages::UserOverrides,
    actor: Option<i64>,
    now: i64,
) -> Result<store::User, ControlError> {
    hosting::validate_username(&new.username)?;
    hosting::validate_display_name(&new.display_name)?;
    let normalized_email = hosting::validate_email(&new.email)?;
    hosting::validate_php(&new.php)?;
    require_php(config, &new.php)?;
    quorum_role(&new.role)?;
    quota::validate(new.quota_mb)?;
    let package = package_by_id(store, package_id)?;
    let mut checked_overrides = overrides.clone();
    packages::validate_overrides(&mut checked_overrides)?;
    let effective = packages::resolve(
        new.quota_mb,
        0,
        &new.php,
        package.as_ref(),
        &checked_overrides,
    );
    packages::validate_effective(&effective)?;
    hosting::validate_php(&effective.php)?;
    require_php(config, &effective.php)?;
    auth::validate_password_with_policy(password, allow_weak_password)
        .map_err(ControlError::InvalidPassword)?;
    let mut stored_new = new.clone();
    stored_new.email = normalized_email;
    let user = store.add_user(
        &stored_new,
        password_hash,
        now,
        config.id_base,
        &config.user_root,
    )?;
    store.set_user_limits(
        user.id,
        package_id,
        effective.quota_mb,
        effective.quota_inodes,
        &effective.php,
        &checked_overrides,
        now,
    )?;
    store.set_state(user.id, hosting::State::Starting, now)?;
    if let Err(error) = stage_os_password(config, user.id, password) {
        let _ = store.remove(user.id);
        return Err(error);
    }
    queue::enqueue(&config.run_dir, user.id)?;
    let user = store
        .user(user.id)?
        .ok_or(ControlError::MissingUser(user.id))?;
    let detail = if allow_weak_password {
        format!("{} allow_weak_password=true", user.username)
    } else {
        user.username.clone()
    };
    audit(store, actor, user.id, "user.create", &detail, now)?;
    Ok(user)
}

fn quorum_role(role: &str) -> Result<(), hosting::HostingError> {
    if role == "root" || role == "user" {
        Ok(())
    } else {
        Err(hosting::HostingError::Role(role.to_string()))
    }
}

fn package_by_id(
    store: &store::Store,
    package_id: Option<i64>,
) -> Result<Option<packages::Package>, ControlError> {
    match package_id {
        Some(id) => store
            .package_by_id(id)?
            .map(Some)
            .ok_or(ControlError::MissingPackage(id)),
        None => Ok(None),
    }
}

/// A user's assigned package, overrides and effective limits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserLimitView {
    /// Assigned package, if any.
    pub package: Option<packages::Package>,
    /// Explicit per-user overrides.
    pub overrides: packages::UserOverrides,
    /// Effective resolved limits.
    pub effective: packages::EffectiveLimits,
}

/// Read effective limits and overrides for one user.
pub fn user_limits(store: &store::Store, user_id: i64) -> Result<UserLimitView, ControlError> {
    hosting::validate_id(user_id)?;
    let user = store
        .user(user_id)?
        .ok_or(ControlError::MissingUser(user_id))?;
    let package = package_by_id(store, user.package_id)?;
    let overrides = store.user_overrides(user_id)?;
    let effective = packages::resolve(
        user.quota_mb,
        user.quota_inodes,
        &user.php,
        package.as_ref(),
        &overrides,
    );
    packages::validate_effective(&effective)?;
    Ok(UserLimitView {
        package,
        overrides,
        effective,
    })
}

fn effective_limits(
    store: &store::Store,
    user: &store::User,
) -> Result<packages::EffectiveLimits, ControlError> {
    let package = package_by_id(store, user.package_id)?;
    let overrides = store.user_overrides(user.id)?;
    let effective = packages::resolve(
        user.quota_mb,
        user.quota_inodes,
        &user.php,
        package.as_ref(),
        &overrides,
    );
    packages::validate_effective(&effective)?;
    Ok(effective)
}

fn enforce_count_limit(current: usize, limit: u32, resource: &str) -> Result<(), ControlError> {
    if limit > 0 && current >= limit as usize {
        return Err(ControlError::PackageLimit(format!(
            "package limit reached: at most {limit} {resource}"
        )));
    }
    Ok(())
}

fn enforce_enabled_limit(current: usize, limit: u32, resource: &str) -> Result<(), ControlError> {
    if limit == 0 {
        return Err(ControlError::PackageLimit(format!(
            "package limit reached: {resource} are disabled (limit 0)"
        )));
    }
    if current >= limit as usize {
        return Err(ControlError::PackageLimit(format!(
            "package limit reached: at most {limit} {resource}"
        )));
    }
    Ok(())
}

/// List packages.
pub fn list_packages(store: &store::Store) -> Result<Vec<packages::Package>, ControlError> {
    Ok(store.packages()?)
}

/// Create a package definition.
pub fn add_package(
    store: &mut store::Store,
    config: &config::Config,
    fields: &packages::PackageFields,
    actor: Option<i64>,
    now: i64,
) -> Result<packages::Package, ControlError> {
    let fields = packages::validate_fields(fields)?;
    require_php(config, &fields.default_php)?;
    let package = store.add_package(&fields, now)?;
    audit_global(store, actor, "package.create", &package.name, now)?;
    Ok(package)
}

/// Update a package and propagate inherited limits to assigned users.
pub fn update_package(
    store: &mut store::Store,
    config: &config::Config,
    package_id: i64,
    fields: &packages::PackageFields,
    actor: Option<i64>,
    now: i64,
) -> Result<packages::Package, ControlError> {
    let fields = packages::validate_fields(fields)?;
    require_php(config, &fields.default_php)?;
    let existing = store
        .package_by_id(package_id)?
        .ok_or(ControlError::MissingPackage(package_id))?;
    let candidate = packages::Package {
        id: existing.id,
        name: fields.name.clone(),
        quota_mb: fields.quota_mb,
        quota_inodes: fields.quota_inodes,
        bandwidth_mb: fields.bandwidth_mb,
        cpu_quota_percent: fields.cpu_quota_percent,
        memory_limit_mb: fields.memory_limit_mb,
        io_weight: fields.io_weight,
        max_processes: fields.max_processes,
        bandwidth_rate_kbps: fields.bandwidth_rate_kbps,
        max_domains: fields.max_domains,
        max_databases: fields.max_databases,
        max_ssh_keys: fields.max_ssh_keys,
        max_cron_jobs: fields.max_cron_jobs,
        sftp_enabled: fields.sftp_enabled,
        webdav_enabled: fields.webdav_enabled,
        ssh_shell_enabled: fields.ssh_shell_enabled,
        php_enabled: fields.php_enabled,
        php_mode: fields.php_mode.clone(),
        max_apps: fields.max_apps,
        cron_enabled: fields.cron_enabled,
        default_php: fields.default_php.clone(),
        created_at: existing.created_at,
        updated_at: now,
    };
    for user in store.users()? {
        if user.package_id != Some(package_id) {
            continue;
        }
        let overrides = store.user_overrides(user.id)?;
        let effective = packages::resolve(
            user.quota_mb,
            user.quota_inodes,
            &user.php,
            Some(&candidate),
            &overrides,
        );
        packages::validate_effective(&effective)?;
    }
    let package = store
        .update_package(package_id, &fields, now)?
        .ok_or(ControlError::MissingPackage(package_id))?;
    for user in store.users()? {
        if user.package_id != Some(package_id) {
            continue;
        }
        let overrides = store.user_overrides(user.id)?;
        let effective = packages::resolve(
            user.quota_mb,
            user.quota_inodes,
            &user.php,
            Some(&package),
            &overrides,
        );
        packages::validate_effective(&effective)?;
        store.set_user_limits(
            user.id,
            Some(package_id),
            effective.quota_mb,
            effective.quota_inodes,
            &effective.php,
            &overrides,
            now,
        )?;
        queue::enqueue(&config.run_dir, user.id)?;
    }
    audit_global(store, actor, "package.update", &package.name, now)?;
    Ok(package)
}

/// Remove an unused package.
pub fn remove_package(
    store: &mut store::Store,
    package_id: i64,
    actor: Option<i64>,
    now: i64,
) -> Result<(), ControlError> {
    if !store.remove_package(package_id)? {
        return Err(ControlError::MissingPackage(package_id));
    }
    audit_global(store, actor, "package.delete", &package_id.to_string(), now)?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn apply_user_limits(
    store: &mut store::Store,
    config: &config::Config,
    user: &store::User,
    package_id: Option<i64>,
    overrides: &packages::UserOverrides,
    actor: Option<i64>,
    action: &str,
    detail: &str,
    now: i64,
) -> Result<store::User, ControlError> {
    let package = package_by_id(store, package_id)?;
    let mut checked = overrides.clone();
    packages::validate_overrides(&mut checked)?;
    let effective = packages::resolve(
        user.quota_mb,
        user.quota_inodes,
        &user.php,
        package.as_ref(),
        &checked,
    );
    packages::validate_effective(&effective)?;
    require_php(config, &effective.php)?;
    store.set_user_limits(
        user.id,
        package_id,
        effective.quota_mb,
        effective.quota_inodes,
        &effective.php,
        &checked,
        now,
    )?;
    queue::enqueue(&config.run_dir, user.id)?;
    audit(store, actor, user.id, action, detail, now)?;
    store
        .user(user.id)?
        .ok_or(ControlError::MissingUser(user.id))
}

/// Assign or clear a user's package, preserving explicit overrides.
pub fn set_user_package(
    store: &mut store::Store,
    config: &config::Config,
    user_id: i64,
    package_id: Option<i64>,
    actor: Option<i64>,
    now: i64,
) -> Result<store::User, ControlError> {
    hosting::validate_id(user_id)?;
    reject_active_rename(store, user_id)?;
    let user = store
        .user(user_id)?
        .ok_or(ControlError::MissingUser(user_id))?;
    let overrides = store.user_overrides(user_id)?;
    let detail = match package_id {
        Some(id) => {
            let package =
                package_by_id(store, Some(id))?.ok_or(ControlError::MissingPackage(id))?;
            package.name
        }
        None => "none".to_string(),
    };
    apply_user_limits(
        store,
        config,
        &user,
        package_id,
        &overrides,
        actor,
        "user.package",
        &detail,
        now,
    )
}

/// Patch semantics for per-user override fields.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OverridePatch {
    /// Set or clear quota_mb override.
    pub quota_mb: Option<Option<u64>>,
    /// Set or clear quota_inodes override.
    pub quota_inodes: Option<Option<u64>>,
    /// Set or clear bandwidth_mb override.
    pub bandwidth_mb: Option<Option<u64>>,
    /// Set or clear cpu_quota_percent override.
    pub cpu_quota_percent: Option<Option<u32>>,
    /// Set or clear memory_limit_mb override.
    pub memory_limit_mb: Option<Option<u64>>,
    /// Set or clear io_weight override.
    pub io_weight: Option<Option<u32>>,
    /// Set or clear max_processes override.
    pub max_processes: Option<Option<u32>>,
    /// Set or clear bandwidth_rate_kbps override.
    pub bandwidth_rate_kbps: Option<Option<u32>>,
    /// Set or clear max_domains override.
    pub max_domains: Option<Option<u32>>,
    /// Set or clear max_databases override.
    pub max_databases: Option<Option<u32>>,
    /// Set or clear max_ssh_keys override.
    pub max_ssh_keys: Option<Option<u32>>,
    /// Set or clear max_cron_jobs override.
    pub max_cron_jobs: Option<Option<u32>>,
    /// Set or clear php override.
    pub php: Option<Option<String>>,
    /// Set or clear sftp_enabled override.
    pub sftp_enabled: Option<Option<bool>>,
    /// Set or clear webdav_enabled override.
    pub webdav_enabled: Option<Option<bool>>,
    /// Set or clear ssh_shell_enabled override.
    pub ssh_shell_enabled: Option<Option<bool>>,
    /// Set or clear php_enabled override.
    pub php_enabled: Option<Option<bool>>,
    /// Set or clear php_mode override.
    pub php_mode: Option<Option<String>>,
    /// Set or clear max_apps override.
    pub max_apps: Option<Option<u32>>,
    /// Set or clear cron_enabled override.
    pub cron_enabled: Option<Option<bool>>,
}

/// Set or clear per-user overrides (optionally clearing all first).
pub fn update_user_overrides(
    store: &mut store::Store,
    config: &config::Config,
    user_id: i64,
    patch: &OverridePatch,
    clear_all: bool,
    actor: Option<i64>,
    now: i64,
) -> Result<store::User, ControlError> {
    hosting::validate_id(user_id)?;
    reject_active_rename(store, user_id)?;
    let user = store
        .user(user_id)?
        .ok_or(ControlError::MissingUser(user_id))?;
    let mut overrides = if clear_all {
        packages::UserOverrides::default()
    } else {
        store.user_overrides(user_id)?
    };
    if let Some(value) = patch.quota_mb {
        overrides.quota_mb = value;
    }
    if let Some(value) = patch.quota_inodes {
        overrides.quota_inodes = value;
    }
    if let Some(value) = patch.bandwidth_mb {
        overrides.bandwidth_mb = value;
    }
    if let Some(value) = patch.cpu_quota_percent {
        overrides.cpu_quota_percent = value;
    }
    if let Some(value) = patch.memory_limit_mb {
        overrides.memory_limit_mb = value;
    }
    if let Some(value) = patch.io_weight {
        overrides.io_weight = value;
    }
    if let Some(value) = patch.max_processes {
        overrides.max_processes = value;
    }
    if let Some(value) = patch.bandwidth_rate_kbps {
        overrides.bandwidth_rate_kbps = value;
    }
    if let Some(value) = patch.max_domains {
        overrides.max_domains = value;
    }
    if let Some(value) = patch.max_databases {
        overrides.max_databases = value;
    }
    if let Some(value) = patch.max_ssh_keys {
        overrides.max_ssh_keys = value;
    }
    if let Some(value) = patch.max_cron_jobs {
        overrides.max_cron_jobs = value;
    }
    if let Some(value) = &patch.php {
        overrides.php = value.clone();
    }
    if let Some(value) = patch.sftp_enabled {
        overrides.sftp_enabled = value;
    }
    if let Some(value) = patch.webdav_enabled {
        overrides.webdav_enabled = value;
    }
    if let Some(value) = patch.ssh_shell_enabled {
        overrides.ssh_shell_enabled = value;
    }
    if let Some(value) = patch.php_enabled {
        overrides.php_enabled = value;
    }
    if let Some(value) = &patch.php_mode {
        overrides.php_mode = value.clone();
    }
    if let Some(value) = patch.max_apps {
        overrides.max_apps = value;
    }
    if let Some(value) = patch.cron_enabled {
        overrides.cron_enabled = value;
    }
    apply_user_limits(
        store,
        config,
        &user,
        user.package_id,
        &overrides,
        actor,
        "user.overrides",
        "update",
        now,
    )
}

/// Enable or disable one user, auditing the change.
pub fn set_user_disabled(
    store: &mut store::Store,
    username: &str,
    disabled: bool,
    actor: Option<i64>,
    now: i64,
) -> Result<store::User, ControlError> {
    let existing = store
        .user_by_login(username)?
        .ok_or(ControlError::MissingUser(0))?;
    reject_active_rename(store, existing.id)?;
    store.set_disabled(username, disabled)?;
    let user = store
        .user_by_login(username)?
        .ok_or(ControlError::MissingUser(0))?;
    audit(
        store,
        actor,
        user.id,
        "user.update",
        if disabled { "disabled" } else { "enabled" },
        now,
    )?;
    Ok(user)
}

/// Change one user's role, enforcing the last-root guard and auditing the change.
pub fn set_user_role(
    store: &mut store::Store,
    username: &str,
    role: &str,
    actor: Option<i64>,
    now: i64,
) -> Result<store::User, ControlError> {
    auth::validate_role(role).map_err(ControlError::InvalidRole)?;
    let existing = store
        .user_by_login(username)?
        .ok_or(ControlError::MissingUser(0))?;
    reject_active_rename(store, existing.id)?;
    store.set_role(username, role)?;
    let user = store
        .user_by_login(username)?
        .ok_or(ControlError::MissingUser(0))?;
    audit(store, actor, user.id, "user.update", "role", now)?;
    Ok(user)
}

/// Update a user's optional email address. Usernames are immutable.
pub fn update_email(
    store: &mut store::Store,
    username: &str,
    email: &str,
    actor: Option<i64>,
    now: i64,
) -> Result<store::User, ControlError> {
    hosting::validate_username(username)?;
    let email = hosting::validate_email(email)?;
    let user = store
        .user_by_login(username)?
        .ok_or_else(|| ControlError::MissingUser(0))?;
    reject_active_rename(store, user.id)?;
    store.set_email(username, &email, now)?;
    audit(store, actor, user.id, "user.email", &email, now)?;
    store
        .user(user.id)?
        .ok_or(ControlError::MissingUser(user.id))
}

/// Update a user's optional display label. Usernames are immutable.
pub fn update_display_name(
    store: &mut store::Store,
    username: &str,
    display_name: &str,
    actor: Option<i64>,
    now: i64,
) -> Result<store::User, ControlError> {
    hosting::validate_username(username)?;
    hosting::validate_display_name(display_name)?;
    let user = store
        .user_by_login(username)?
        .ok_or_else(|| ControlError::MissingUser(0))?;
    reject_active_rename(store, user.id)?;
    store.set_display_name(username, display_name, now)?;
    audit(
        store,
        actor,
        user.id,
        "user.display_name",
        display_name,
        now,
    )?;
    store
        .user(user.id)?
        .ok_or(ControlError::MissingUser(user.id))
}

fn stage_os_password(
    config: &config::Config,
    user_id: i64,
    password: &str,
) -> Result<(), ControlError> {
    if config.ssh_password_auth {
        os_password::stage(&config.run_dir, user_id, password)?;
    }
    Ok(())
}

/// Replace a user's panel password and hand the plaintext to the root helper
/// once for OS shadow synchronization when password SSH/SFTP is enabled.
pub fn set_user_password(
    store: &mut store::Store,
    config: &config::Config,
    user_id: i64,
    password: &str,
    actor: Option<i64>,
    now: i64,
) -> Result<(), ControlError> {
    hosting::validate_id(user_id)?;
    reject_active_rename(store, user_id)?;
    let user = store
        .user(user_id)?
        .ok_or(ControlError::MissingUser(user_id))?;
    auth::validate_password(password).map_err(ControlError::InvalidPassword)?;
    let hash = auth::hash_password(password).map_err(ControlError::Crypto)?;
    stage_os_password(config, user_id, password)?;
    if let Err(error) = store.set_password(&user.username, &hash) {
        os_password::clear(&config.run_dir, user_id);
        return Err(error.into());
    }
    if config.ssh_password_auth {
        queue::enqueue(&config.run_dir, user_id)?;
    }
    audit(store, actor, user_id, "user.update", "password", now)?;
    Ok(())
}

/// Change the authenticated user's password while keeping the current session.
pub fn change_password_keep_session(
    store: &mut store::Store,
    config: &config::Config,
    username: &str,
    password: &str,
    token_hash: &[u8],
) -> Result<usize, ControlError> {
    let user = store
        .user_by_login(username)?
        .ok_or_else(|| ControlError::MissingUser(0))?;
    reject_active_rename(store, user.id)?;
    auth::validate_password(password).map_err(ControlError::InvalidPassword)?;
    let hash = auth::hash_password(password).map_err(ControlError::Crypto)?;
    stage_os_password(config, user.id, password)?;
    let revoked = match store.set_password_keep_session(username, &hash, token_hash) {
        Ok(revoked) => revoked,
        Err(error) => {
            os_password::clear(&config.run_dir, user.id);
            return Err(error.into());
        }
    };
    if config.ssh_password_auth {
        queue::enqueue(&config.run_dir, user.id)?;
    }
    Ok(revoked)
}

/// Apply a start, stop or delete transition.
pub fn user_action(
    store: &mut store::Store,
    config: &config::Config,
    id: i64,
    action: UserAction,
    actor: Option<i64>,
    now: i64,
) -> Result<store::User, ControlError> {
    hosting::validate_id(id)?;
    reject_active_rename(store, id)?;
    let existing = store.user(id)?.ok_or(ControlError::MissingUser(id))?;
    if existing.state == "suspended" && action != UserAction::Delete {
        return Err(ControlError::Feature(
            "resume the suspended account before starting or stopping it".to_string(),
        ));
    }
    if action == UserAction::Delete {
        store.remove_domains_for(id)?;
    }
    store.set_state(id, action.state(), now)?;
    queue::enqueue(&config.run_dir, id)?;
    let user = store.user(id)?.ok_or(ControlError::MissingUser(id))?;
    audit(store, actor, id, "user.action", action.as_str(), now)?;
    Ok(user)
}

/// Validate a bounded single-line operator reason/message.
fn validate_notice_text(value: &str, max: usize, default: &str) -> Result<String, ControlError> {
    let trimmed = value.trim();
    let text = if trimmed.is_empty() { default } else { trimmed };
    if text.len() > max || text.chars().any(char::is_control) {
        return Err(ControlError::Feature(
            "reason must be a single line of at most 256 printable characters".to_string(),
        ));
    }
    Ok(text.to_string())
}

/// Suspend an account, revoking its sessions and blocking helper services.
pub fn suspend_user(
    store: &mut store::Store,
    config: &config::Config,
    user_id: i64,
    reason: &str,
    actor: Option<i64>,
    now: i64,
) -> Result<store::User, ControlError> {
    hosting::validate_id(user_id)?;
    reject_active_rename(store, user_id)?;
    let user = store
        .user(user_id)?
        .ok_or(ControlError::MissingUser(user_id))?;
    if matches!(user.state.as_str(), "deleted" | "deleting") {
        return Err(ControlError::Feature(
            "deleted users cannot be suspended".to_string(),
        ));
    }
    if user.role == "root" && !user.disabled {
        let active_roots = store
            .users()?
            .into_iter()
            .filter(|candidate| {
                candidate.role == "root"
                    && !candidate.disabled
                    && candidate.id != user.id
                    && !matches!(
                        candidate.state.as_str(),
                        "deleted" | "deleting" | "suspended"
                    )
            })
            .count();
        if active_roots == 0 {
            return Err(ControlError::Feature(
                "refusing to suspend the last active root user".to_string(),
            ));
        }
    }
    let reason = validate_notice_text(reason, 256, "Suspended by operator")?;
    let updated = store
        .suspend_user(user_id, &reason, now)?
        .ok_or(ControlError::MissingUser(user_id))?;
    store.delete_user_sessions(user_id)?;
    queue::enqueue(&config.run_dir, user_id)?;
    audit(
        store,
        actor,
        user_id,
        "user.action",
        &format!("suspend {reason}"),
        now,
    )?;
    let _ = store.add_notification(
        user_id,
        "account",
        "warning",
        &format!("Your account has been suspended: {reason}"),
        now,
    );
    Ok(updated)
}

/// Lift a suspension; the account returns to `stopped` until started.
pub fn resume_user(
    store: &mut store::Store,
    config: &config::Config,
    user_id: i64,
    actor: Option<i64>,
    now: i64,
) -> Result<store::User, ControlError> {
    hosting::validate_id(user_id)?;
    reject_active_rename(store, user_id)?;
    let user = store
        .user(user_id)?
        .ok_or(ControlError::MissingUser(user_id))?;
    if user.state != "suspended" {
        return Err(ControlError::Feature("user is not suspended".to_string()));
    }
    let updated = store
        .resume_user(user_id, now)?
        .ok_or(ControlError::MissingUser(user_id))?;
    queue::enqueue(&config.run_dir, user_id)?;
    audit(store, actor, user_id, "user.action", "resume", now)?;
    let _ = store.add_notification(
        user_id,
        "account",
        "info",
        "Your account suspension has been lifted; start the account to restore service.",
        now,
    );
    Ok(updated)
}

/// List recent notifications for one user.
pub fn list_notifications(
    store: &store::Store,
    user_id: i64,
) -> Result<Vec<store::Notification>, ControlError> {
    if store.user(user_id)?.is_none() {
        return Err(ControlError::MissingUser(user_id));
    }
    Ok(store.notifications(user_id, 100)?)
}

/// Mark one notification (or all unread notifications) as read.
pub fn mark_notifications_read(
    store: &mut store::Store,
    user_id: i64,
    id: Option<i64>,
    all: bool,
    actor: Option<i64>,
    now: i64,
) -> Result<usize, ControlError> {
    if store.user(user_id)?.is_none() {
        return Err(ControlError::MissingUser(user_id));
    }
    match (id, all) {
        (Some(id), false) if id > 0 => {}
        (None, true) => {}
        _ => {
            return Err(ControlError::Feature(
                "provide either a positive notification id or all=true".to_string(),
            ))
        }
    }
    let changed = store.mark_notifications_read(user_id, id, now)?;
    audit(
        store,
        actor,
        user_id,
        "notification.read",
        &match id {
            Some(id) => format!("id {id}"),
            None => "all".to_string(),
        },
        now,
    )?;
    Ok(changed)
}

/// Public TOTP enrollment state for one user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TotpStatus {
    /// Whether TOTP is confirmed and required at login.
    pub enabled: bool,
    /// Whether a pending unconfirmed setup exists.
    pub pending: bool,
    /// Remaining unused recovery codes.
    pub recovery_codes_remaining: u64,
}

/// New pending TOTP enrollment material.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TotpSetup {
    /// Base32 secret for manual entry.
    pub secret: String,
    /// `otpauth://` URI for authenticator apps.
    pub otpauth_uri: String,
}

/// Read TOTP enrollment status for one user.
pub fn totp_status(store: &store::Store, user_id: i64) -> Result<TotpStatus, ControlError> {
    if store.user(user_id)?.is_none() {
        return Err(ControlError::MissingUser(user_id));
    }
    let record = store.totp(user_id)?;
    let enabled = record.as_ref().is_some_and(|record| record.enabled);
    Ok(TotpStatus {
        enabled,
        pending: record.is_some() && !enabled,
        recovery_codes_remaining: if enabled {
            store.recovery_codes_remaining(user_id)?
        } else {
            0
        },
    })
}

fn totp_aad(user_id: i64) -> String {
    format!("totp:{user_id}")
}

fn open_totp_secret(
    config: &config::Config,
    record: &store::TotpRecord,
) -> Result<(Vec<u8>, String), ControlError> {
    let key = secrets::SecretKey::load_or_create(&config.state_dir)?;
    let encoded = key.open(&totp_aad(record.user_id), &record.sealed)?;
    let secret = totp::decode_base32(&encoded)
        .ok_or_else(|| ControlError::Totp("stored TOTP secret is invalid".to_string()))?;
    Ok((secret, encoded))
}

/// Begin TOTP enrollment, returning a new pending secret and URI.
pub fn setup_totp(
    store: &mut store::Store,
    config: &config::Config,
    user_id: i64,
    actor: Option<i64>,
    now: i64,
) -> Result<TotpSetup, ControlError> {
    let user = store
        .user(user_id)?
        .ok_or(ControlError::MissingUser(user_id))?;
    if store.totp(user_id)?.is_some_and(|record| record.enabled) {
        return Err(ControlError::Feature(
            "two-factor authentication is already enabled".to_string(),
        ));
    }
    let raw = totp::generate_secret().map_err(ControlError::Crypto)?;
    let encoded = totp::encode_base32(&raw);
    let key = secrets::SecretKey::load_or_create(&config.state_dir)?;
    let sealed = key.seal(&totp_aad(user_id), &encoded)?;
    store.upsert_totp_setup(user_id, &sealed, now)?;
    audit(store, actor, user_id, "totp.setup", "", now)?;
    Ok(TotpSetup {
        secret: encoded.clone(),
        otpauth_uri: totp::otpauth_uri("r3panel", &user.username, &raw),
    })
}

/// Confirm pending TOTP enrollment and return one-time recovery codes.
pub fn enable_totp(
    store: &mut store::Store,
    config: &config::Config,
    user_id: i64,
    code: &str,
    actor: Option<i64>,
    now: i64,
) -> Result<Vec<String>, ControlError> {
    let record = store
        .totp(user_id)?
        .ok_or_else(|| ControlError::Feature("start TOTP setup first".to_string()))?;
    if record.enabled {
        return Err(ControlError::Feature(
            "two-factor authentication is already enabled".to_string(),
        ));
    }
    let (secret, _) = open_totp_secret(config, &record)?;
    let step = totp::verify(&secret, code, now, record.last_used_step)
        .ok_or_else(|| ControlError::Totp("invalid two-factor code".to_string()))?;
    let mut codes = Vec::with_capacity(totp::RECOVERY_CODE_COUNT);
    let mut hashes = Vec::with_capacity(totp::RECOVERY_CODE_COUNT);
    for _ in 0..totp::RECOVERY_CODE_COUNT {
        let code = totp::generate_recovery_code().map_err(ControlError::Crypto)?;
        let hash = totp::recovery_code_hash(&code)
            .ok_or_else(|| ControlError::Crypto("recovery code generation failed".to_string()))?;
        hashes.push(hash);
        codes.push(code);
    }
    store.enable_totp(user_id, step, &hashes, now)?;
    audit(store, actor, user_id, "totp.enable", "", now)?;
    let _ = store.add_notification(
        user_id,
        "security",
        "info",
        "Two-factor authentication was enabled for your account.",
        now,
    );
    Ok(codes)
}

/// Verify a TOTP code or recovery code for an enabled user, consuming one-use
/// state and auditing the login/recovery event.
pub fn verify_totp(
    store: &mut store::Store,
    config: &config::Config,
    user_id: i64,
    code: &str,
    now: i64,
) -> Result<bool, ControlError> {
    let Some(record) = store.totp(user_id)? else {
        return Ok(false);
    };
    if !record.enabled {
        return Ok(false);
    }
    if let Some(hash) = totp::recovery_code_hash(code) {
        if store.consume_recovery_code(user_id, &hash, now)? {
            audit(store, None, user_id, "totp.recovery", "", now)?;
            let _ = store.add_notification(
                user_id,
                "security",
                "warning",
                "A two-factor recovery code was used to sign in.",
                now,
            );
            return Ok(true);
        }
    }
    let (secret, _) = open_totp_secret(config, &record)?;
    if let Some(step) = totp::verify(&secret, code, now, record.last_used_step) {
        store.update_totp_last_used(user_id, step)?;
        return Ok(true);
    }
    Ok(false)
}

/// Disable TOTP after re-verifying the account password and a TOTP/recovery
/// code. The caller may revoke other sessions after this succeeds.
pub fn disable_totp(
    store: &mut store::Store,
    config: &config::Config,
    user_id: i64,
    password: &str,
    code: &str,
    actor: Option<i64>,
    now: i64,
) -> Result<(), ControlError> {
    let user = store
        .user(user_id)?
        .ok_or(ControlError::MissingUser(user_id))?;
    if !store.totp(user_id)?.is_some_and(|record| record.enabled) {
        return Err(ControlError::Feature(
            "two-factor authentication is not enabled".to_string(),
        ));
    }
    let found = store
        .user_by_name(&user.username)
        .map_err(ControlError::Accounts)?;
    let Some((_, hash)) = found else {
        return Err(ControlError::MissingUser(user_id));
    };
    if !auth::verify_password(&hash, password) {
        return Err(ControlError::InvalidPassword(
            "invalid password".to_string(),
        ));
    }
    if !verify_totp(store, config, user_id, code, now)? {
        return Err(ControlError::Totp("invalid two-factor code".to_string()));
    }
    store.delete_totp(user_id)?;
    audit(store, actor, user_id, "totp.disable", "", now)?;
    let _ = store.add_notification(
        user_id,
        "security",
        "warning",
        "Two-factor authentication was disabled for your account.",
        now,
    );
    Ok(())
}

fn reject_active_rename(store: &store::Store, user_id: i64) -> Result<(), ControlError> {
    if store.active_rename_for_user(user_id)?.is_some() {
        return Err(ControlError::RenameConflict(
            "an admin rename is in progress for this user".to_string(),
        ));
    }
    Ok(())
}

/// Request an explicit admin-only rename maintenance job for a stopped user.
pub fn request_rename(
    store: &mut store::Store,
    config: &config::Config,
    user_id: i64,
    new_username: &str,
    actor: Option<i64>,
    now: i64,
) -> Result<store::RenameJob, ControlError> {
    hosting::validate_id(user_id)?;
    let new_username = hosting::validate_username(new_username)?;
    let user = store
        .user(user_id)?
        .ok_or(ControlError::MissingUser(user_id))?;
    if store.active_rename_for_user(user_id)?.is_some() {
        return Err(ControlError::RenameConflict(
            "a rename is already pending for this user".to_string(),
        ));
    }
    if user.state != "stopped" {
        return Err(ControlError::RenameConflict(
            "user must be stopped before rename".to_string(),
        ));
    }
    if user.username == new_username {
        return Err(ControlError::RenameInvalid(
            "new username must differ from the current username".to_string(),
        ));
    }
    if store.user_by_login(&new_username)?.is_some() {
        return Err(store::StoreError::DuplicateUsername(new_username).into());
    }
    let prefix = format!("{}_", user.username);
    for database in store.user_databases(user_id)? {
        if database.state != "active" {
            return Err(ControlError::RenameConflict(
                "wait for pending database deletion before rename".to_string(),
            ));
        }
        let suffix = database.name.strip_prefix(&prefix).ok_or_else(|| {
            ControlError::RenameInvalid(
                "stored database name does not match the current username prefix".to_string(),
            )
        })?;
        let new_name = format!("{new_username}_{suffix}");
        if new_name.len() > 64 {
            return Err(ControlError::RenameInvalid(
                "renamed database name would exceed 64 bytes".to_string(),
            ));
        }
        if store.database_name_exists(&new_name)? {
            return Err(ControlError::RenameConflict(format!(
                "database `{new_name}` already exists"
            )));
        }
    }
    let job = store.add_rename_job(user_id, &user.username, &new_username, now)?;
    queue::enqueue(&config.run_dir, user_id)?;
    audit(
        store,
        actor,
        user_id,
        "user.rename.request",
        &format!("{} -> {} job {}", user.username, new_username, job.id),
        now,
    )?;
    Ok(job)
}

/// Per-domain target options accepted by create/update.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DomainOptions {
    /// `php`, `static` or `app`; absent keeps/defaults the current kind.
    pub target_kind: Option<String>,
    /// Relative web root under the user's home.
    pub web_path: Option<String>,
    /// PHP version for php targets.
    pub php: Option<String>,
    /// Per-domain PHP INI settings JSON.
    pub php_settings_json: Option<String>,
    /// Per-domain PHP extension JSON.
    pub php_extensions_json: Option<String>,
    /// Static SPA fallback toggle.
    pub spa_fallback: Option<bool>,
    /// App backing an app target.
    pub app_id: Option<i64>,
    /// Explicit port for an app target (defaults to the app's port).
    pub target_port: Option<u16>,
    /// Per-domain TLS mode: `off`, `on` or `redirect`.
    pub tls_mode: Option<String>,
}

/// Resolve and validate the TLS mode for a domain create/update.
fn resolve_domain_tls(
    config: &config::Config,
    host: &str,
    options: &DomainOptions,
    current: Option<&store::Domain>,
) -> Result<String, ControlError> {
    let mode = match options.tls_mode.as_deref() {
        Some(value) => domains::normalize_tls_mode(value)?,
        None => current
            .map(|domain| domain.tls_mode.clone())
            .unwrap_or_else(|| "off".to_string()),
    };
    if mode != "off" {
        if tls::is_wildcard(host) {
            return Err(ControlError::Feature(
                "wildcard TLS requires DNS-01 and is not supported; enable TLS on a concrete hostname"
                    .to_string(),
            ));
        }
        if current.is_some_and(|domain| domain.tls_source == "custom") {
            return Ok(mode);
        }
        if !config.acme_enabled {
            return Err(ControlError::Feature(
                "automatic TLS is disabled; configure acme_enabled, acme_email and the ACME client"
                    .to_string(),
            ));
        }
        let email = hosting::validate_email(&config.acme_email)?;
        if email.is_empty() {
            return Err(ControlError::Feature(
                "automatic TLS requires a configured acme_email".to_string(),
            ));
        }
    }
    Ok(mode)
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn resolve_domain_fields(
    store: &store::Store,
    config: &config::Config,
    owner: &store::User,
    limits: &packages::EffectiveLimits,
    options: &DomainOptions,
    current: Option<&store::Domain>,
) -> Result<
    (
        String,
        String,
        String,
        String,
        String,
        bool,
        Option<i64>,
        Option<u16>,
    ),
    ControlError,
> {
    let target_kind = options
        .target_kind
        .clone()
        .or_else(|| current.map(|domain| domain.target_kind.clone()))
        .unwrap_or_else(|| "php".to_string());
    if !matches!(target_kind.as_str(), "php" | "static" | "app") {
        return Err(ControlError::Feature(
            "target_kind must be php, static or app".to_string(),
        ));
    }
    let keep_current_kind = current.is_some_and(|domain| domain.target_kind == target_kind);
    let default_web_path = current
        .map(|domain| domain.web_path.clone())
        .unwrap_or_else(|| domains::DEFAULT_WEB_PATH.to_string());
    let web_path =
        domains::normalize_web_path(options.web_path.as_deref().unwrap_or(&default_web_path))?;
    match target_kind.as_str() {
        "php" => {
            if !limits.php_enabled {
                return Err(ControlError::Feature(
                    "PHP hosting is disabled for this user".to_string(),
                ));
            }
            let php_version = options
                .php
                .clone()
                .or_else(|| {
                    (keep_current_kind && current.is_some_and(|d| !d.php.is_empty()))
                        .then(|| current.map(|d| d.php.clone()).unwrap_or_default())
                })
                .unwrap_or_else(|| owner.php.clone());
            hosting::validate_php(&php_version)?;
            require_php(config, &php_version)?;
            let settings_raw = options
                .php_settings_json
                .as_deref()
                .or_else(|| {
                    keep_current_kind
                        .then(|| current.map(|d| d.php_settings_json.as_str()))
                        .flatten()
                })
                .unwrap_or("{}");
            let settings = php::validate_settings_json(settings_raw)?;
            let extensions_raw = options
                .php_extensions_json
                .as_deref()
                .or_else(|| {
                    keep_current_kind
                        .then(|| current.map(|d| d.php_extensions_json.as_str()))
                        .flatten()
                })
                .unwrap_or("[]");
            let extensions =
                php::validate_extensions_json(extensions_raw, &limits.php_mode, &php_version)?;
            Ok((
                "php".to_string(),
                web_path,
                php_version,
                settings,
                extensions,
                false,
                None,
                None,
            ))
        }
        "static" => {
            let spa_fallback = options
                .spa_fallback
                .or_else(|| keep_current_kind.then(|| current.is_some_and(|d| d.spa_fallback)))
                .unwrap_or(false);
            Ok((
                "static".to_string(),
                web_path,
                String::new(),
                "{}".to_string(),
                "[]".to_string(),
                spa_fallback,
                None,
                None,
            ))
        }
        _ => {
            if limits.max_apps == 0 {
                return Err(ControlError::Feature(
                    "app hosting is disabled for this user (max_apps is 0)".to_string(),
                ));
            }
            let app_id = options.app_id.or_else(|| {
                keep_current_kind
                    .then(|| current.and_then(|d| d.app_id))
                    .flatten()
            });
            let app = match app_id {
                Some(id) => {
                    let app = store
                        .app_by_id(id)?
                        .filter(|app| app.user_id == owner.id)
                        .ok_or(ControlError::MissingApp(id))?;
                    Some(app)
                }
                None => None,
            };
            let requested_port = options.target_port.or_else(|| {
                keep_current_kind
                    .then(|| current.and_then(|d| d.target_port))
                    .flatten()
            });
            let target_port = match (requested_port, app.as_ref().and_then(|app| app.port)) {
                (Some(port), _) => apps::validate_port(i64::from(port))?,
                (None, Some(port)) => port,
                (None, None) => {
                    return Err(ControlError::Feature(
                        "app target needs an app with a port or an explicit target_port"
                            .to_string(),
                    ))
                }
            };
            Ok((
                "app".to_string(),
                web_path,
                String::new(),
                "{}".to_string(),
                "[]".to_string(),
                false,
                app_id,
                Some(target_port),
            ))
        }
    }
}

/// Bind and queue a hostname to a user's web path (default PHP target).
#[allow(clippy::too_many_arguments)]
pub fn create_domain(
    store: &mut store::Store,
    config: &config::Config,
    user_id: i64,
    host: &str,
    web_path: Option<&str>,
    php: Option<&str>,
    actor: Option<i64>,
    now: i64,
) -> Result<store::Domain, ControlError> {
    let options = DomainOptions {
        web_path: web_path.map(str::to_string),
        php: php.map(str::to_string),
        ..DomainOptions::default()
    };
    create_domain_with_options(store, config, user_id, host, &options, actor, now)
}

/// Bind and queue a hostname with an explicit three-kind target.
#[allow(clippy::too_many_arguments)]
pub fn create_domain_with_options(
    store: &mut store::Store,
    config: &config::Config,
    user_id: i64,
    host: &str,
    options: &DomainOptions,
    actor: Option<i64>,
    now: i64,
) -> Result<store::Domain, ControlError> {
    hosting::validate_id(user_id)?;
    reject_active_rename(store, user_id)?;
    let owner = store
        .user(user_id)?
        .ok_or(ControlError::MissingUser(user_id))?;
    let host = domains::normalize(host)?;
    let limits = effective_limits(store, &owner)?;
    let (target_kind, web_path, php_version, settings, extensions, spa, app_id, target_port) =
        resolve_domain_fields(store, config, &owner, &limits, options, None)?;
    let tls_mode = resolve_domain_tls(config, &host, options, None)?;
    let domain_count = store
        .domains()?
        .into_iter()
        .filter(|domain| domain.user_id == user_id && domain.host != host)
        .count();
    enforce_enabled_limit(domain_count, limits.max_domains, "domains")?;
    let token = token::random_hex(32)?;
    match store.add_domain_full(
        &host,
        user_id,
        &target_kind,
        &web_path,
        &php_version,
        &settings,
        &extensions,
        spa,
        app_id,
        target_port,
        &token,
    ) {
        Ok(()) => {}
        Err(store::StoreError::DuplicateDomain(_))
            if store.domain_owner(&host)? == Some(user_id)
                && store.domain(&host)?.is_some_and(|domain| {
                    domain.target_kind == target_kind
                        && domain.web_path == web_path
                        && domain.php == php_version
                        && domain.php_settings_json == settings
                        && domain.php_extensions_json == extensions
                        && domain.spa_fallback == spa
                        && domain.app_id == app_id
                        && domain.target_port == target_port
                        && domain.tls_mode == tls_mode
                }) => {}
        Err(error) => return Err(error.into()),
    }
    if tls_mode != "off" {
        let existing = store
            .domain(&host)?
            .ok_or_else(|| ControlError::MissingDomain(host.clone()))?;
        if existing.tls_mode != tls_mode || existing.tls_status == "disabled" {
            store.update_domain_tls(&host, &tls_mode, "pending", None, None, "")?;
        }
    }
    queue::enqueue(&config.run_dir, user_id)?;
    let domain = store
        .domain(&host)?
        .ok_or_else(|| ControlError::MissingDomain(host.clone()))?;
    audit(store, actor, user_id, "domain.add", &host, now)?;
    Ok(domain)
}

/// Import or clear a customer-supplied certificate/key pair for one domain.
///
/// The bundle is sealed with the local state key before SQLite storage; the
/// root helper validates it with OpenSSL, installs root-only files and records
/// active/error status through the normal domain TLS fields.
#[allow(clippy::too_many_arguments, clippy::cognitive_complexity)]
pub fn set_domain_custom_tls(
    store: &mut store::Store,
    config: &config::Config,
    user_id: i64,
    host: &str,
    cert_pem: &str,
    key_pem: &str,
    actor: Option<i64>,
    now: i64,
) -> Result<store::Domain, ControlError> {
    hosting::validate_id(user_id)?;
    reject_active_rename(store, user_id)?;
    let host = domains::normalize(host)?;
    let owner = store
        .user(user_id)?
        .ok_or(ControlError::MissingUser(user_id))?;
    if matches!(owner.state.as_str(), "deleting" | "deleted") {
        return Err(ControlError::Feature(
            "deleted users cannot change domain TLS".to_string(),
        ));
    }
    store
        .domain(&host)?
        .filter(|domain| domain.user_id == user_id)
        .ok_or_else(|| ControlError::MissingDomain(host.clone()))?;
    if cert_pem.trim().is_empty() && key_pem.trim().is_empty() {
        store.clear_domain_custom_tls(&host, now)?;
        queue::enqueue(&config.run_dir, user_id)?;
        audit(store, actor, user_id, "domain.tls.custom.clear", &host, now)?;
    } else {
        if cert_pem.trim().is_empty() || key_pem.trim().is_empty() {
            return Err(ControlError::Feature(
                "provide both certificate and private key, or clear both".to_string(),
            ));
        }
        let cert = cert_pem.trim();
        let key = key_pem.trim();
        tls::validate_custom_pair(cert, key).map_err(ControlError::Feature)?;
        let payload = serde_json::json!({ "cert": cert, "key": key }).to_string();
        let secret_key = secrets::SecretKey::load_or_create(&config.state_dir)?;
        let sealed = secret_key.seal(&tls::custom_tls_aad(&host), &payload)?;
        if !store.set_domain_custom_tls(&host, &sealed, now)? {
            return Err(ControlError::MissingDomain(host.clone()));
        }
        queue::enqueue(&config.run_dir, user_id)?;
        audit(store, actor, user_id, "domain.tls.custom", &host, now)?;
        let _ = store.add_notification(
            user_id,
            "security",
            "info",
            &format!("Custom certificate imported for {host}; helper validation is pending."),
            now,
        );
    }
    store
        .domain(&host)?
        .ok_or_else(|| ControlError::MissingDomain(host))
}

/// Update a domain's web path and/or PHP version (default PHP target).
#[allow(clippy::too_many_arguments)]
pub fn update_domain(
    store: &mut store::Store,
    config: &config::Config,
    user_id: i64,
    host: &str,
    web_path: Option<&str>,
    php: Option<&str>,
    actor: Option<i64>,
    now: i64,
) -> Result<store::Domain, ControlError> {
    let options = DomainOptions {
        web_path: web_path.map(str::to_string),
        php: php.map(str::to_string),
        ..DomainOptions::default()
    };
    update_domain_with_options(store, config, user_id, host, &options, actor, now)
}

/// Update a domain target, settings and routing options.
#[allow(clippy::too_many_arguments)]
pub fn update_domain_with_options(
    store: &mut store::Store,
    config: &config::Config,
    user_id: i64,
    host: &str,
    options: &DomainOptions,
    actor: Option<i64>,
    now: i64,
) -> Result<store::Domain, ControlError> {
    hosting::validate_id(user_id)?;
    reject_active_rename(store, user_id)?;
    let host = domains::normalize(host)?;
    let owner = store
        .user(user_id)?
        .ok_or(ControlError::MissingUser(user_id))?;
    let current = store
        .domain(&host)?
        .filter(|domain| domain.user_id == user_id)
        .ok_or_else(|| ControlError::MissingDomain(host.clone()))?;
    let limits = effective_limits(store, &owner)?;
    let (target_kind, web_path, php_version, settings, extensions, spa, app_id, target_port) =
        resolve_domain_fields(store, config, &owner, &limits, options, Some(&current))?;
    let tls_mode = resolve_domain_tls(config, &host, options, Some(&current))?;
    store.update_domain_full(
        &host,
        user_id,
        &target_kind,
        &web_path,
        &php_version,
        &settings,
        &extensions,
        spa,
        app_id,
        target_port,
    )?;
    if tls_mode != current.tls_mode || options.tls_mode.is_some() {
        let (status, expires_at, checked_at, error) = if tls_mode == "off" {
            ("disabled", None, None, String::new())
        } else if current.tls_mode != "off"
            && current.tls_status == "active"
            && current.tls_expires_at.is_some()
        {
            (
                "active",
                current.tls_expires_at,
                current.tls_checked_at,
                current.tls_error.clone(),
            )
        } else {
            ("pending", None, None, String::new())
        };
        if tls_mode != current.tls_mode
            || status != current.tls_status
            || expires_at != current.tls_expires_at
            || checked_at != current.tls_checked_at
            || error != current.tls_error
        {
            store.update_domain_tls(&host, &tls_mode, status, expires_at, checked_at, &error)?;
            audit(
                store,
                actor,
                user_id,
                "domain.tls",
                &format!("{host} mode={tls_mode} status={status}"),
                now,
            )?;
        }
    }
    queue::enqueue(&config.run_dir, user_id)?;
    let domain = store
        .domain(&host)?
        .ok_or_else(|| ControlError::MissingDomain(host.clone()))?;
    audit(store, actor, user_id, "domain.update", &host, now)?;
    Ok(domain)
}

/// Options for creating one domain sub-path route.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DomainRouteOptions {
    /// Normalized path prefix such as `/api/`.
    pub path_prefix: String,
    /// `app` or `static`.
    pub target_kind: String,
    /// Optional app backing the route.
    pub app_id: Option<i64>,
    /// Optional explicit port for an app route.
    pub target_port: Option<u16>,
    /// Required relative static directory for a static route.
    pub web_path: Option<String>,
}

/// Add one validated sub-path route under an owned domain.
#[allow(clippy::too_many_arguments)]
pub fn add_domain_route(
    store: &mut store::Store,
    config: &config::Config,
    user_id: i64,
    host: &str,
    options: &DomainRouteOptions,
    actor: Option<i64>,
    now: i64,
) -> Result<store::DomainPathRoute, ControlError> {
    hosting::validate_id(user_id)?;
    reject_active_rename(store, user_id)?;
    let host = domains::normalize(host)?;
    let owner = store
        .user(user_id)?
        .ok_or(ControlError::MissingUser(user_id))?;
    let domain = store
        .domain(&host)?
        .filter(|domain| domain.user_id == user_id)
        .ok_or_else(|| ControlError::MissingDomain(host.clone()))?;
    let limits = effective_limits(store, &owner)?;
    let path_prefix = domains::normalize_route_prefix(&options.path_prefix)?;
    let (target_kind, app_id, target_port, web_path) = match options.target_kind.as_str() {
        "app" => {
            if limits.max_apps == 0 {
                return Err(ControlError::Feature(
                    "app hosting is disabled for this user (max_apps is 0)".to_string(),
                ));
            }
            let app = match options.app_id {
                Some(id) => Some(
                    store
                        .app_by_id(id)?
                        .filter(|app| app.user_id == owner.id)
                        .ok_or(ControlError::MissingApp(id))?,
                ),
                None => None,
            };
            let port = match (options.target_port, app.as_ref().and_then(|app| app.port)) {
                (Some(port), _) => apps::validate_port(i64::from(port))?,
                (None, Some(port)) => port,
                (None, None) => {
                    return Err(ControlError::Feature(
                        "app route needs an app with a port or an explicit target_port".to_string(),
                    ))
                }
            };
            ("app".to_string(), options.app_id, Some(port), String::new())
        }
        "static" => {
            let web = options.web_path.as_deref().ok_or_else(|| {
                ControlError::Feature("static route needs a web_path".to_string())
            })?;
            let web = domains::normalize_web_path(web)?;
            ("static".to_string(), None, None, web)
        }
        _ => {
            return Err(ControlError::Feature(
                "route target_kind must be app or static".to_string(),
            ))
        }
    };
    let route = store.add_domain_path_route(
        &domain.host,
        &path_prefix,
        &target_kind,
        app_id,
        target_port,
        &web_path,
        now,
    )?;
    queue::enqueue(&config.run_dir, user_id)?;
    audit(
        store,
        actor,
        user_id,
        "domain.route.add",
        &format!("{} {}", domain.host, path_prefix),
        now,
    )?;
    Ok(route)
}

/// Remove one sub-path route from an owned domain.
pub fn delete_domain_route(
    store: &mut store::Store,
    config: &config::Config,
    user_id: i64,
    host: &str,
    route_id: i64,
    actor: Option<i64>,
    now: i64,
) -> Result<(), ControlError> {
    hosting::validate_id(user_id)?;
    reject_active_rename(store, user_id)?;
    let host = domains::normalize(host)?;
    let domain = store
        .domain(&host)?
        .filter(|domain| domain.user_id == user_id)
        .ok_or_else(|| ControlError::MissingDomain(host.clone()))?;
    if !store.remove_domain_path_route(&domain.host, route_id)? {
        return Err(ControlError::MissingRoute(route_id));
    }
    queue::enqueue(&config.run_dir, user_id)?;
    audit(
        store,
        actor,
        user_id,
        "domain.route.remove",
        &format!("{} {}", domain.host, route_id),
        now,
    )?;
    Ok(())
}

/// Queue a DNS verification attempt, returning the canonical host and user.
pub fn verify_domain(
    store: &mut store::Store,
    config: &config::Config,
    host: &str,
    actor: Option<i64>,
    now: i64,
) -> Result<(String, i64), ControlError> {
    let host = domains::normalize(host)?;
    let user_id = store
        .domain_owner(&host)?
        .ok_or_else(|| ControlError::MissingDomain(host.clone()))?;
    reject_active_rename(store, user_id)?;
    queue::enqueue(&config.run_dir, user_id)?;
    audit(store, actor, user_id, "domain.verify", &host, now)?;
    Ok((host, user_id))
}

/// Unbind a hostname, returning the canonical host and user.
pub fn delete_domain(
    store: &mut store::Store,
    config: &config::Config,
    host: &str,
    actor: Option<i64>,
    now: i64,
) -> Result<(String, i64), ControlError> {
    let host = domains::normalize(host)?;
    let user_id = store
        .domain_owner(&host)?
        .ok_or_else(|| ControlError::MissingDomain(host.clone()))?;
    reject_active_rename(store, user_id)?;
    let user_id = store
        .remove_domain(&host)?
        .ok_or_else(|| ControlError::MissingDomain(host.clone()))?;
    queue::enqueue(&config.run_dir, user_id)?;
    audit(store, actor, user_id, "domain.remove", &host, now)?;
    Ok((host, user_id))
}

/// Add a validated SSH public key to a user and queue key synchronization.
pub fn add_user_key(
    store: &mut store::Store,
    config: &config::Config,
    user_id: i64,
    name: &str,
    public_key: &str,
    actor: Option<i64>,
    now: i64,
) -> Result<store::UserKey, ControlError> {
    hosting::validate_id(user_id)?;
    reject_active_rename(store, user_id)?;
    let user = store
        .user(user_id)?
        .ok_or(ControlError::MissingUser(user_id))?;
    let limits = effective_limits(store, &user)?;
    enforce_count_limit(
        store.user_keys(user_id)?.len(),
        limits.max_ssh_keys,
        "SSH keys",
    )?;
    let name = keys::validate_name(name)?;
    let parsed = keys::parse_public_key(public_key)?;
    let key = store.add_user_key(user_id, &name, &parsed.canonical, &parsed.fingerprint, now)?;
    queue::enqueue(&config.run_dir, user_id)?;
    audit(
        store,
        actor,
        user_id,
        "key.add",
        &format!("{} {}", key.id, key.name),
        now,
    )?;
    Ok(key)
}

/// Remove one SSH key from a user and queue key synchronization.
pub fn remove_user_key(
    store: &mut store::Store,
    config: &config::Config,
    user_id: i64,
    key_id: i64,
    actor: Option<i64>,
    now: i64,
) -> Result<(), ControlError> {
    hosting::validate_id(user_id)?;
    reject_active_rename(store, user_id)?;
    if !store.remove_user_key(user_id, key_id)? {
        return Err(ControlError::MissingKey(key_id));
    }
    queue::enqueue(&config.run_dir, user_id)?;
    audit(
        store,
        actor,
        user_id,
        "key.remove",
        &key_id.to_string(),
        now,
    )?;
    Ok(())
}

/// Create a custom-named database for a user and queue helper convergence.
pub fn add_user_database(
    store: &mut store::Store,
    config: &config::Config,
    user_id: i64,
    name: &str,
    password_user: bool,
    actor: Option<i64>,
    now: i64,
) -> Result<store::UserDatabase, ControlError> {
    hosting::validate_id(user_id)?;
    reject_active_rename(store, user_id)?;
    let owner = store
        .user(user_id)?
        .ok_or(ControlError::MissingUser(user_id))?;
    let limits = effective_limits(store, &owner)?;
    let name = databases::validate_name(&owner.username, name)?;
    let active_databases = store
        .user_databases(user_id)?
        .into_iter()
        .filter(|database| database.state == "active")
        .count();
    enforce_enabled_limit(active_databases, limits.max_databases, "databases")?;
    let sealed = if password_user {
        Some(new_database_secret(config, &name)?.0)
    } else {
        None
    };
    let database = store.add_user_database_with_secret(user_id, &name, sealed.as_ref(), now)?;
    queue::enqueue(&config.run_dir, user_id)?;
    audit(
        store,
        actor,
        user_id,
        "database.create",
        &format!("{} {}", database.id, database.name),
        now,
    )?;
    Ok(database)
}

/// Mark a database for deletion by the helper.
pub fn delete_user_database(
    store: &mut store::Store,
    config: &config::Config,
    user_id: i64,
    database_id: i64,
    actor: Option<i64>,
    now: i64,
) -> Result<(), ControlError> {
    hosting::validate_id(user_id)?;
    reject_active_rename(store, user_id)?;
    if !store.mark_database_deleting(user_id, database_id)? {
        return Err(ControlError::MissingDatabase(database_id));
    }
    queue::enqueue(&config.run_dir, user_id)?;
    audit(
        store,
        actor,
        user_id,
        "database.delete",
        &database_id.to_string(),
        now,
    )?;
    Ok(())
}

fn owned_active_database(
    store: &store::Store,
    user_id: i64,
    database_id: i64,
) -> Result<store::UserDatabase, ControlError> {
    hosting::validate_id(user_id)?;
    let database = store
        .user_database(database_id)?
        .ok_or(ControlError::MissingDatabase(database_id))?;
    if database.user_id != user_id || database.state != "active" {
        return Err(ControlError::MissingDatabase(database_id));
    }
    Ok(database)
}

fn new_database_secret(
    config: &config::Config,
    database_name: &str,
) -> Result<(secrets::SealedSecret, String), ControlError> {
    let password = token::random_hex(32)?;
    let key = secrets::SecretKey::load_or_create(&config.state_dir)?;
    let sealed = key.seal(database_name, &password)?;
    Ok((sealed, password))
}

/// Enable or disable a database's optional password account.
pub fn set_database_password_user(
    store: &mut store::Store,
    config: &config::Config,
    user_id: i64,
    database_id: i64,
    enabled: bool,
    actor: Option<i64>,
    now: i64,
) -> Result<store::UserDatabase, ControlError> {
    reject_active_rename(store, user_id)?;
    let database = owned_active_database(store, user_id, database_id)?;
    if using_password_user(&database) == enabled {
        return Ok(database);
    }
    let updated = if enabled {
        let (sealed, _) = new_database_secret(config, &database.name)?;
        store
            .enable_database_password(user_id, database_id, &sealed, now)?
            .ok_or(ControlError::MissingDatabase(database_id))?
    } else {
        store
            .disable_database_password(user_id, database_id)?
            .ok_or(ControlError::MissingDatabase(database_id))?
    };
    queue::enqueue(&config.run_dir, user_id)?;
    audit(
        store,
        actor,
        user_id,
        if enabled {
            "database.password.enable"
        } else {
            "database.password.disable"
        },
        &database.name,
        now,
    )?;
    Ok(updated)
}

fn using_password_user(database: &store::UserDatabase) -> bool {
    database.password_user
}

/// Generate a new password, increment the secret version and queue convergence.
pub fn rotate_database_password(
    store: &mut store::Store,
    config: &config::Config,
    user_id: i64,
    database_id: i64,
    actor: Option<i64>,
    now: i64,
) -> Result<databases::DatabaseCredentials, ControlError> {
    reject_active_rename(store, user_id)?;
    let database = owned_active_database(store, user_id, database_id)?;
    if !using_password_user(&database) {
        return Err(ControlError::DatabasePasswordDisabled(database_id));
    }
    let (sealed, password) = new_database_secret(config, &database.name)?;
    let updated = store
        .rotate_database_password(user_id, database_id, &sealed, now)?
        .ok_or(ControlError::MissingSecret(database_id))?;
    queue::enqueue(&config.run_dir, user_id)?;
    audit(
        store,
        actor,
        user_id,
        "database.password.rotate",
        &format!("{} v{}", updated.name, updated.password_version),
        now,
    )?;
    Ok(databases::DatabaseCredentials {
        username: crate::names::database_password_user(&updated.name),
        password,
        version: updated.password_version,
        rotated_at: updated.password_rotated_at.unwrap_or(now),
    })
}

/// Decrypt and return one database's current password credentials.
pub fn reveal_database_password(
    store: &mut store::Store,
    config: &config::Config,
    user_id: i64,
    database_id: i64,
    actor: Option<i64>,
    now: i64,
) -> Result<databases::DatabaseCredentials, ControlError> {
    let database = owned_active_database(store, user_id, database_id)?;
    if !using_password_user(&database) {
        return Err(ControlError::DatabasePasswordDisabled(database_id));
    }
    let secret = store
        .database_secret(database_id)?
        .ok_or(ControlError::MissingSecret(database_id))?;
    let key = secrets::SecretKey::load(&config.state_dir)?;
    let password = key.open(&database.name, &secret.sealed)?;
    audit(
        store,
        actor,
        user_id,
        "database.password.reveal",
        &format!("{} v{}", database.name, secret.version),
        now,
    )?;
    Ok(databases::DatabaseCredentials {
        username: crate::names::database_password_user(&database.name),
        password,
        version: secret.version,
        rotated_at: secret.rotated_at,
    })
}

/// Record metadata for a database backup created outside the panel.
#[allow(clippy::too_many_arguments)]
pub fn add_database_backup(
    store: &mut store::Store,
    user_id: i64,
    database_id: i64,
    label: &str,
    size_bytes: u64,
    checksum_sha256: Option<&str>,
    status: Option<&str>,
    actor: Option<i64>,
    now: i64,
) -> Result<store::DatabaseBackup, ControlError> {
    reject_active_rename(store, user_id)?;
    let database = owned_active_database(store, user_id, database_id)?;
    let label = databases::validate_backup_label(label)?;
    let checksum = databases::validate_backup_checksum(checksum_sha256.unwrap_or(""))?;
    let status = databases::validate_backup_status(status.unwrap_or("recorded"))?;
    let backup = store
        .add_database_backup(
            user_id,
            database_id,
            &label,
            size_bytes,
            &checksum,
            &status,
            now,
        )?
        .ok_or(ControlError::MissingDatabase(database_id))?;
    audit(
        store,
        actor,
        user_id,
        "database.backup.record",
        &format!("{} backup {} {}", database.name, backup.id, backup.label),
        now,
    )?;
    Ok(backup)
}

/// List recorded backup metadata for one active database.
pub fn list_database_backups(
    store: &store::Store,
    user_id: i64,
    database_id: i64,
) -> Result<Vec<store::DatabaseBackup>, ControlError> {
    let _database = owned_active_database(store, user_id, database_id)?;
    Ok(store.database_backups(user_id, database_id)?)
}

/// Remove one backup metadata row.
pub fn remove_database_backup(
    store: &mut store::Store,
    user_id: i64,
    database_id: i64,
    backup_id: i64,
    actor: Option<i64>,
    now: i64,
) -> Result<(), ControlError> {
    reject_active_rename(store, user_id)?;
    let database = owned_active_database(store, user_id, database_id)?;
    if !store.remove_database_backup(user_id, database_id, backup_id)? {
        return Err(ControlError::MissingBackup(backup_id));
    }
    audit(
        store,
        actor,
        user_id,
        "database.backup.remove",
        &format!("{} backup {}", database.name, backup_id),
        now,
    )?;
    Ok(())
}

/// Fields for creating or updating a cron job.
#[derive(Debug, Clone, Copy, Default)]
pub struct CronJobFields<'a> {
    /// Five-field schedule, or `None` when unchanged.
    pub schedule: Option<&'a str>,
    /// Command, or `None` when unchanged.
    pub command: Option<&'a str>,
    /// Enabled flag, or `None` to keep/default true.
    pub enabled: Option<bool>,
    /// Timeout seconds, or `None` to default/keep current.
    pub timeout_seconds: Option<u32>,
    /// Memory MiB, or `None` to default/keep current.
    pub memory_mb: Option<u32>,
}

/// Add a validated cron job and queue the user's crontab rewrite.
pub fn add_cron_job(
    store: &mut store::Store,
    config: &config::Config,
    user_id: i64,
    fields: &CronJobFields<'_>,
    actor: Option<i64>,
    now: i64,
) -> Result<store::CronJob, ControlError> {
    hosting::validate_id(user_id)?;
    reject_active_rename(store, user_id)?;
    let user = store
        .user(user_id)?
        .ok_or(ControlError::MissingUser(user_id))?;
    let limits = effective_limits(store, &user)?;
    if !limits.cron_enabled {
        return Err(ControlError::Feature(
            "cron is disabled for this user".to_string(),
        ));
    }
    enforce_count_limit(
        store.cron_jobs(user_id)?.len(),
        limits.max_cron_jobs,
        "cron jobs",
    )?;
    let schedule = cron::validate_schedule(fields.schedule.unwrap_or(""))?;
    let command = cron::validate_command(fields.command.unwrap_or(""))?;
    let enabled = fields.enabled.unwrap_or(true);
    let timeout_seconds = cron::validate_timeout(
        fields
            .timeout_seconds
            .unwrap_or(cron::DEFAULT_TIMEOUT_SECONDS),
    )?;
    let memory_mb = cron::validate_memory(fields.memory_mb.unwrap_or(cron::DEFAULT_MEMORY_MB))?;
    let job = store.add_cron_job(
        user_id,
        &schedule,
        &command,
        enabled,
        timeout_seconds,
        memory_mb,
        now,
    )?;
    queue::enqueue(&config.run_dir, user_id)?;
    audit(store, actor, user_id, "cron.add", &job.id.to_string(), now)?;
    Ok(job)
}

/// Update a cron job; omitted fields keep their current values.
pub fn update_cron_job(
    store: &mut store::Store,
    config: &config::Config,
    user_id: i64,
    job_id: i64,
    fields: &CronJobFields<'_>,
    actor: Option<i64>,
    now: i64,
) -> Result<store::CronJob, ControlError> {
    hosting::validate_id(user_id)?;
    reject_active_rename(store, user_id)?;
    let user = store
        .user(user_id)?
        .ok_or(ControlError::MissingUser(user_id))?;
    let limits = effective_limits(store, &user)?;
    let current = store
        .cron_job(user_id, job_id)?
        .ok_or(ControlError::MissingCron(job_id))?;
    if fields.enabled.unwrap_or(current.enabled) && !limits.cron_enabled {
        return Err(ControlError::Feature(
            "cron is disabled for this user".to_string(),
        ));
    }
    let schedule = match fields.schedule {
        Some(value) => cron::validate_schedule(value)?,
        None => current.schedule,
    };
    let command = match fields.command {
        Some(value) => cron::validate_command(value)?,
        None => current.command,
    };
    let enabled = fields.enabled.unwrap_or(current.enabled);
    let timeout_seconds =
        cron::validate_timeout(fields.timeout_seconds.unwrap_or(current.timeout_seconds))?;
    let memory_mb = cron::validate_memory(fields.memory_mb.unwrap_or(current.memory_mb))?;
    let job = store
        .update_cron_job(
            user_id,
            job_id,
            &schedule,
            &command,
            enabled,
            timeout_seconds,
            memory_mb,
            now,
        )?
        .ok_or(ControlError::MissingCron(job_id))?;
    queue::enqueue(&config.run_dir, user_id)?;
    audit(
        store,
        actor,
        user_id,
        "cron.update",
        &job_id.to_string(),
        now,
    )?;
    Ok(job)
}

/// Remove a cron job and queue the user's crontab rewrite.
pub fn remove_cron_job(
    store: &mut store::Store,
    config: &config::Config,
    user_id: i64,
    job_id: i64,
    actor: Option<i64>,
    now: i64,
) -> Result<(), ControlError> {
    hosting::validate_id(user_id)?;
    reject_active_rename(store, user_id)?;
    if !store.remove_cron_job(user_id, job_id)? {
        return Err(ControlError::MissingCron(job_id));
    }
    queue::enqueue(&config.run_dir, user_id)?;
    audit(
        store,
        actor,
        user_id,
        "cron.remove",
        &job_id.to_string(),
        now,
    )?;
    Ok(())
}

fn validate_app_fields(
    user: &store::User,
    config: &config::Config,
    limits: &packages::EffectiveLimits,
    fields: &store::AppFields,
) -> Result<store::AppFields, ControlError> {
    let name = apps::validate_name(&fields.name)?;
    let runtime = apps::validate_runtime(&fields.runtime)?;
    let working_dir = apps::validate_working_dir(&fields.working_dir)?;
    let php_bin = if runtime == "php" {
        if !limits.php_enabled {
            return Err(ControlError::Feature(
                "PHP hosting is disabled for this user".to_string(),
            ));
        }
        Some(apps::php_cli_bin(config, &limits.php)?)
    } else {
        None
    };
    let _ = apps::app_argv_for(
        &user.username,
        &config.user_root,
        &runtime,
        &fields.command,
        php_bin.as_deref(),
    )?;
    let command = fields.command.trim().to_string();
    let env_json = apps::validate_env_json(&fields.env_json)?;
    let port = match fields.port {
        Some(port) => Some(apps::validate_port(i64::from(port))?),
        None => None,
    };
    Ok(store::AppFields {
        name,
        runtime,
        working_dir,
        command,
        env_json,
        port,
        autostart: fields.autostart,
        enabled: fields.enabled,
    })
}

/// Add a validated app to a user and queue helper convergence.
pub fn add_app(
    store: &mut store::Store,
    config: &config::Config,
    user_id: i64,
    fields: &store::AppFields,
    actor: Option<i64>,
    now: i64,
) -> Result<store::App, ControlError> {
    hosting::validate_id(user_id)?;
    reject_active_rename(store, user_id)?;
    let user = store
        .user(user_id)?
        .ok_or(ControlError::MissingUser(user_id))?;
    let limits = effective_limits(store, &user)?;
    enforce_enabled_limit(store.user_apps(user_id)?.len(), limits.max_apps, "apps")?;
    let validated = validate_app_fields(&user, config, &limits, fields)?;
    let app = store.add_app(user_id, &validated, now)?;
    queue::enqueue(&config.run_dir, user_id)?;
    audit(
        store,
        actor,
        user_id,
        "app.create",
        &format!("{} {}", app.id, app.name),
        now,
    )?;
    Ok(app)
}

/// Replace a validated app definition and queue helper convergence.
pub fn update_app(
    store: &mut store::Store,
    config: &config::Config,
    user_id: i64,
    app_id: i64,
    fields: &store::AppFields,
    actor: Option<i64>,
    now: i64,
) -> Result<store::App, ControlError> {
    hosting::validate_id(user_id)?;
    reject_active_rename(store, user_id)?;
    let user = store
        .user(user_id)?
        .ok_or(ControlError::MissingUser(user_id))?;
    if store
        .app_by_id(app_id)?
        .filter(|app| app.user_id == user_id)
        .is_none()
    {
        return Err(ControlError::MissingApp(app_id));
    }
    let limits = effective_limits(store, &user)?;
    let validated = validate_app_fields(&user, config, &limits, fields)?;
    let app = store
        .update_app(user_id, app_id, &validated, now)?
        .ok_or(ControlError::MissingApp(app_id))?;
    queue::enqueue(&config.run_dir, user_id)?;
    audit(
        store,
        actor,
        user_id,
        "app.update",
        &format!("{} {}", app.id, app.name),
        now,
    )?;
    Ok(app)
}

/// Remove an unreferenced app and queue helper cleanup.
pub fn delete_app(
    store: &mut store::Store,
    config: &config::Config,
    user_id: i64,
    app_id: i64,
    actor: Option<i64>,
    now: i64,
) -> Result<(), ControlError> {
    hosting::validate_id(user_id)?;
    reject_active_rename(store, user_id)?;
    let app = store
        .app_by_id(app_id)?
        .filter(|app| app.user_id == user_id)
        .ok_or(ControlError::MissingApp(app_id))?;
    if store.app_in_use(app_id)? {
        return Err(ControlError::AppInUse(app_id));
    }
    store.remove_app(user_id, app_id)?;
    queue::enqueue(&config.run_dir, user_id)?;
    audit(
        store,
        actor,
        user_id,
        "app.delete",
        &format!("{} {}", app.id, app.name),
        now,
    )?;
    Ok(())
}

/// Start, stop, restart or deploy an app through desired state and the helper.
#[allow(clippy::cognitive_complexity)]
pub fn app_action(
    store: &mut store::Store,
    config: &config::Config,
    user_id: i64,
    app_id: i64,
    action: &str,
    actor: Option<i64>,
    now: i64,
) -> Result<store::App, ControlError> {
    hosting::validate_id(user_id)?;
    reject_active_rename(store, user_id)?;
    let app = store
        .app_by_id(app_id)?
        .filter(|app| app.user_id == user_id)
        .ok_or(ControlError::MissingApp(app_id))?;
    if action == "deploy" {
        if app.runtime != "php" {
            return Err(ControlError::Feature(
                "deploy is only supported for php runtime apps".to_string(),
            ));
        }
        let user = store
            .user(user_id)?
            .ok_or(ControlError::MissingUser(user_id))?;
        let limits = effective_limits(store, &user)?;
        if !limits.php_enabled {
            return Err(ControlError::Feature(
                "PHP hosting is disabled for this user".to_string(),
            ));
        }
        if limits.max_apps == 0 {
            return Err(ControlError::Feature(
                "app hosting is disabled for this user (max_apps is 0)".to_string(),
            ));
        }
        if !app.enabled || !app.autostart {
            return Err(ControlError::Feature(
                "start the app before deploying".to_string(),
            ));
        }
        apps::php_cli_bin(config, &limits.php)?;
        let job = store.create_app_deployment(app.id, user_id, now)?;
        queue::enqueue(&config.run_dir, user_id)?;
        audit(
            store,
            actor,
            user_id,
            "app.deploy",
            &format!("{} {} job {}", app.id, app.name, job.id),
            now,
        )?;
        return Ok(app);
    }
    let (enabled, autostart) = match action {
        "start" => (true, true),
        "stop" => (false, app.autostart),
        "restart" => (true, true),
        _ => {
            return Err(ControlError::Feature(
                "app action must be start, stop, restart or deploy".to_string(),
            ))
        }
    };
    let updated = store
        .set_app_runtime(user_id, app_id, enabled, autostart, now)?
        .ok_or(ControlError::MissingApp(app_id))?;
    queue::enqueue(&config.run_dir, user_id)?;
    audit(
        store,
        actor,
        user_id,
        "app.action",
        &format!("{} {} {}", app.id, app.name, action),
        now,
    )?;
    Ok(updated)
}

/// Diagnostics snapshot for one app worker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppDiagnosticsView {
    /// App definition.
    pub app: store::App,
    /// Latest helper-measured systemd status.
    pub status: store::AppStatus,
    /// Whether the unit is active/running according to the latest sample.
    pub healthy: bool,
    /// Generated systemd restart policy.
    pub restart_policy: &'static str,
    /// Generated systemd restart backoff delay in seconds.
    pub restart_sec: u32,
    /// App log path.
    pub log_path: String,
    /// Tail of the app log.
    pub log_lines: Vec<String>,
    /// Latest Composer deployment job, if any.
    pub latest_deployment: Option<store::AppDeployment>,
}

/// Read status, restart policy, log tail and latest deployment for one app.
pub fn app_diagnostics(
    store: &store::Store,
    config: &config::Config,
    user: &store::User,
    app: &store::App,
) -> Result<AppDiagnosticsView, ControlError> {
    let status = store
        .app_status(app.id)?
        .unwrap_or_else(|| store::AppStatus {
            app_id: app.id,
            state: "unknown".to_string(),
            ..store::AppStatus::default()
        });
    let healthy = status.state == "active" && status.sub_state == "running";
    let (log_path, log_lines) = app_log_lines(store, config, user, app, 40)?;
    let latest_deployment = store.latest_app_deployment(app.id)?;
    Ok(AppDiagnosticsView {
        app: app.clone(),
        status,
        healthy,
        restart_policy: apps::APP_RESTART_POLICY,
        restart_sec: apps::APP_RESTART_SECONDS,
        log_path,
        log_lines,
        latest_deployment,
    })
}

/// Read the last `limit` lines (1-1000) of an app log as text.
///
/// Prefer the bounded helper snapshot stored in `app_status.log_tail` so the
/// home-isolated panel service can serve logs; local root/CLI use without a
/// helper snapshot falls back to reading the log file directly.
pub fn app_log_lines(
    store: &store::Store,
    config: &config::Config,
    user: &store::User,
    app: &store::App,
    limit: u32,
) -> Result<(String, Vec<String>), ControlError> {
    let path = names::app_log_in(&config.app_log_dir, &user.username, &app.name);
    let path_text = path.display().to_string();
    let content = match store.app_status(app.id)? {
        Some(status) if !status.log_tail.is_empty() => status.log_tail,
        _ => match std::fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.file_type().is_file() => {
                std::fs::read_to_string(&path).unwrap_or_default()
            }
            _ => String::new(),
        },
    };
    let max = limit.clamp(1, 1000) as usize;
    let mut lines: Vec<String> = content.lines().map(str::to_string).collect();
    if lines.len() > max {
        lines = lines.split_off(lines.len() - max);
    }
    Ok((path_text, lines))
}

/// Result of one queued tenant file operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileOperationOutcome {
    /// Random operation id used in the queue spool.
    pub id: String,
    /// `completed` or `pending`.
    pub status: String,
    /// Human-readable result or queued message.
    pub message: String,
}

/// Normalize an octal file mode to three canonical octal digits (`0644` -> `644`).
pub fn normalize_file_mode(value: &str) -> Result<String, ControlError> {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.len() > 4 {
        return Err(ControlError::File(
            "mode must be one to four octal digits (for example 644 or 0755)".to_string(),
        ));
    }
    if !trimmed.bytes().all(|byte| (b'0'..=b'7').contains(&byte)) {
        return Err(ControlError::File(
            "mode must contain only octal digits 0-7".to_string(),
        ));
    }
    let parsed = u32::from_str_radix(trimmed, 8)
        .map_err(|_| ControlError::File("invalid octal mode".to_string()))?;
    if parsed > 0o777 {
        return Err(ControlError::File(
            "mode may not set special bits (maximum 0777)".to_string(),
        ));
    }
    Ok(format!("{parsed:03o}"))
}

/// Validate and queue one tenant file operation (chmod, compress or extract).
///
/// The request is written into the private helper queue spool and the user id
/// is queued so systemd wakes `r3panel-helper`. When `wait_millis` is nonzero
/// this polls for the helper's bounded result file.
#[allow(clippy::too_many_arguments, clippy::cognitive_complexity)]
pub fn request_file_operation(
    store: &mut store::Store,
    config: &config::Config,
    user_id: i64,
    kind: &str,
    path: &str,
    mode: Option<&str>,
    actor: Option<i64>,
    wait_millis: u64,
    now: i64,
) -> Result<FileOperationOutcome, ControlError> {
    hosting::validate_id(user_id)?;
    reject_active_rename(store, user_id)?;
    let user = store
        .user(user_id)?
        .ok_or(ControlError::MissingUser(user_id))?;
    if matches!(user.state.as_str(), "deleted" | "deleting" | "suspended") {
        return Err(ControlError::Feature(
            "file operations are not available for this account state".to_string(),
        ));
    }
    let limits = effective_limits(store, &user)?;
    if !limits.webdav_enabled {
        return Err(ControlError::Feature(
            "WebDAV/Files is disabled for this account".to_string(),
        ));
    }
    let kind = kind.trim().to_ascii_lowercase();
    if !matches!(kind.as_str(), "chmod" | "compress" | "extract") {
        return Err(ControlError::File(
            "kind must be chmod, compress or extract".to_string(),
        ));
    }
    if path.is_empty() || path.len() > 1024 {
        return Err(ControlError::File(
            "path must be 1-1024 bytes relative to the account home".to_string(),
        ));
    }
    crate::files::validate_relative(path)
        .map_err(|error| ControlError::File(format!("path: {error}")))?;
    let normalized_mode = match mode {
        Some(value) if !value.trim().is_empty() => Some(normalize_file_mode(value)?),
        _ => None,
    };
    if kind == "chmod" {
        if normalized_mode.is_none() {
            return Err(ControlError::File(
                "mode is required for chmod (for example 644 or 755)".to_string(),
            ));
        }
    } else if normalized_mode.is_some() {
        return Err(ControlError::File(
            "mode is only accepted for chmod".to_string(),
        ));
    }
    if kind == "extract" {
        let lower = path.to_ascii_lowercase();
        if !(lower.ends_with(".tar.gz") || lower.ends_with(".tgz") || lower.ends_with(".zip")) {
            return Err(ControlError::File(
                "extract supports .tar.gz, .tgz and .zip archives".to_string(),
            ));
        }
    }
    let id = token::random_hex(16)?;
    let payload = serde_json::json!({
        "id": id,
        "user_id": user_id,
        "kind": kind,
        "path": path,
        "mode": normalized_mode,
    });
    queue::request_file_operation(&config.run_dir, &id, &payload.to_string())?;
    queue::enqueue(&config.run_dir, user_id)?;
    audit(
        store,
        actor,
        user_id,
        "files.operation",
        &format!("{kind} {path}"),
        now,
    )?;
    let mut outcome = FileOperationOutcome {
        id: id.clone(),
        status: "pending".to_string(),
        message: format!("{kind} queued"),
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(wait_millis);
    while wait_millis > 0 && std::time::Instant::now() < deadline {
        if let Some(raw) = queue::take_file_operation_result(&config.run_dir, &id)? {
            let value: serde_json::Value = serde_json::from_str(&raw)
                .map_err(|_| ControlError::File("malformed helper result".to_string()))?;
            let ok = value.get("ok").and_then(serde_json::Value::as_bool) == Some(true);
            let message = value
                .get("message")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("file operation failed")
                .to_string();
            if !ok {
                return Err(ControlError::File(message));
            }
            outcome.status = "completed".to_string();
            outcome.message = message;
            return Ok(outcome);
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    Ok(outcome)
}

/// Result of a queued PHP-FPM test/reload request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhpReloadOutcome {
    /// `completed` or `pending`.
    pub status: String,
    /// Helper result or queued message.
    pub message: String,
}

/// Queue a root-helper PHP-FPM config test and reload of active services.
pub fn request_php_reload(
    store: &mut store::Store,
    config: &config::Config,
    actor: Option<i64>,
    wait_millis: u64,
    now: i64,
) -> Result<PhpReloadOutcome, ControlError> {
    let _ = queue::take_php_reload_result(&config.run_dir);
    if queue::php_reload_requested(&config.run_dir)? {
        return Err(ControlError::UpdateConflict(
            "a PHP-FPM reload request is already pending".to_string(),
        ));
    }
    queue::request_php_reload(&config.run_dir)?;
    audit_global(
        store,
        actor,
        "php.reload.request",
        "PHP-FPM test and reload requested",
        now,
    )?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(wait_millis);
    while wait_millis > 0 && std::time::Instant::now() < deadline {
        if let Some(raw) = queue::take_php_reload_result(&config.run_dir)? {
            if let Some(message) = raw.strip_prefix("ok:") {
                return Ok(PhpReloadOutcome {
                    status: "completed".to_string(),
                    message: message.trim().to_string(),
                });
            }
            let message = raw
                .strip_prefix("error:")
                .unwrap_or(&raw)
                .trim()
                .to_string();
            return Err(ControlError::PhpRuntime(message));
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    Ok(PhpReloadOutcome {
        status: "pending".to_string(),
        message: "PHP-FPM test/reload queued".to_string(),
    })
}

/// A newly created API token: metadata plus the one-time plaintext secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreatedApiToken {
    /// Plaintext `r3t_...` secret, shown once and never stored.
    pub token: String,
    /// Stored metadata row.
    pub record: store::ApiToken,
}

/// Create a scoped API token for a panel user and audit its metadata.
pub fn create_api_token(
    store: &mut store::Store,
    user_id: i64,
    name: &str,
    scopes: &[String],
    expires_at: Option<i64>,
    actor: Option<i64>,
    now: i64,
) -> Result<CreatedApiToken, ControlError> {
    hosting::validate_id(user_id)?;
    if store.user(user_id)?.is_none() {
        return Err(ControlError::MissingUser(user_id));
    }
    if store.api_tokens(user_id)?.len() >= tokens::MAX_TOKENS_PER_USER {
        return Err(tokens::TokenError::Limit.into());
    }
    let name = tokens::validate_name(name)?;
    let scopes = tokens::normalize_scopes(scopes)?;
    if expires_at.is_some_and(|expires_at| expires_at <= now) {
        return Err(tokens::TokenError::Expiry.into());
    }
    let secret = tokens::new_token().map_err(ControlError::Crypto)?;
    let token_hash = tokens::hash(&secret);
    let record = store.add_api_token(
        user_id,
        &name,
        &token_hash,
        &tokens::scopes_to_string(&scopes),
        expires_at,
        now,
    )?;
    audit(
        store,
        actor,
        user_id,
        "token.create",
        &format!("{} {} [{}]", record.id, record.name, scopes.join(",")),
        now,
    )?;
    Ok(CreatedApiToken {
        token: secret,
        record,
    })
}

/// List API token metadata for one user.
pub fn list_api_tokens(
    store: &store::Store,
    user_id: i64,
) -> Result<Vec<store::ApiToken>, ControlError> {
    hosting::validate_id(user_id)?;
    if store.user(user_id)?.is_none() {
        return Err(ControlError::MissingUser(user_id));
    }
    Ok(store.api_tokens(user_id)?)
}

/// Revoke one API token and audit the revocation (never the secret).
pub fn revoke_api_token(
    store: &mut store::Store,
    user_id: i64,
    token_id: i64,
    actor: Option<i64>,
    now: i64,
) -> Result<(), ControlError> {
    hosting::validate_id(user_id)?;
    if store.user(user_id)?.is_none() {
        return Err(ControlError::MissingUser(user_id));
    }
    let token = store
        .api_tokens(user_id)?
        .into_iter()
        .find(|token| token.id == token_id)
        .ok_or(ControlError::MissingToken(token_id))?;
    if !store.revoke_api_token(user_id, token_id)? {
        return Err(ControlError::MissingToken(token_id));
    }
    audit(
        store,
        actor,
        user_id,
        "token.revoke",
        &format!("{} {}", token.id, token.name),
        now,
    )?;
    Ok(())
}

/// Mark an update job failed, audit it, and optionally remove its trigger
/// marker. Returns any cleanup failures.
#[allow(clippy::too_many_arguments)]
pub fn fail_update_job(
    store: &mut store::Store,
    config: &config::Config,
    job: &store::UpdateJob,
    stage: &str,
    detail: &str,
    now: i64,
    require_active: bool,
    remove_marker: bool,
) -> Result<(), String> {
    let detail = update_job::single_line(detail, update_job::MAX_ERROR_LEN);
    let log_stage = if stage.trim().is_empty() {
        "failed"
    } else {
        stage
    };
    let log_stage = update_job::single_line(log_stage, update_job::MAX_STAGE_LEN);
    let log_message = update_job::single_line(&detail, update_job::MAX_LOG_LEN);
    let _ = store.set_update_job_progress(
        job.id,
        &log_stage,
        None,
        (!log_message.is_empty()).then_some(log_message.as_str()),
        now,
    );
    let mut problems = Vec::new();
    let finished = match store.finish_update_job(job.id, "failed", stage, "", &detail, now) {
        Ok(Some(_)) => true,
        Ok(None) => {
            if require_active {
                problems.push(format!("job {} was no longer active", job.id));
            }
            false
        }
        Err(error) => {
            problems.push(format!("marking failed: {error}"));
            false
        }
    };
    if require_active || finished {
        let audit_detail = update_job::single_line(
            &format!(
                "job {} version {} {stage} error {detail}",
                job.id, job.target_version
            ),
            update_job::MAX_ERROR_LEN,
        );
        if let Err(error) = audit_global(store, None, "update.failed", &audit_detail, now) {
            problems.push(format!("auditing failure: {error}"));
        }
    }
    if remove_marker {
        if let Err(error) = queue::remove_update_request(&config.run_dir) {
            problems.push(format!("removing update marker: {error}"));
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("; "))
    }
}

fn abort_update_request(
    store: &mut store::Store,
    config: &config::Config,
    job: &store::UpdateJob,
    stage: &str,
    cause: ControlError,
    now: i64,
) -> ControlError {
    match fail_update_job(
        store,
        config,
        job,
        stage,
        &cause.to_string(),
        now,
        true,
        true,
    ) {
        Ok(()) => cause,
        Err(cleanup) => ControlError::UpdateInvalid(format!("{cause}; cleanup: {cleanup}")),
    }
}

/// Queue one signed control-plane update job for the root helper.
pub fn request_update(
    store: &mut store::Store,
    config: &config::Config,
    target_version: &str,
    actor: Option<i64>,
    now: i64,
) -> Result<store::UpdateJob, ControlError> {
    let version =
        update_job::validate_version(target_version).map_err(ControlError::UpdateInvalid)?;
    if store.active_update_check()?.is_some() {
        return Err(ControlError::UpdateConflict(
            "a latest-version check is in progress; wait for it to finish".to_string(),
        ));
    }
    let job = match store.add_update_job(&version, now) {
        Ok(job) => job,
        Err(store::StoreError::UpdateJobActive) => {
            return Err(ControlError::UpdateConflict(
                "an update job is already active; wait for it to finish".to_string(),
            ));
        }
        Err(store::StoreError::UpdateCheckActive) => {
            return Err(ControlError::UpdateConflict(
                "a latest-version check is in progress; wait for it to finish".to_string(),
            ));
        }
        Err(error) => return Err(error.into()),
    };
    if let Err(error) = audit_global(
        store,
        actor,
        "update.request",
        &format!("job {} version {version}", job.id),
        now,
    ) {
        return Err(abort_update_request(
            store,
            config,
            &job,
            "audit_failed",
            error,
            now,
        ));
    }
    if let Err(error) = queue::request_update(&config.run_dir) {
        return Err(abort_update_request(
            store,
            config,
            &job,
            "queue_failed",
            error.into(),
            now,
        ));
    }
    Ok(job)
}

/// Record in-progress stage/percentage and optional terminal log line for an
/// active update job without changing its status or audit trail.
pub fn set_update_job_progress(
    store: &mut store::Store,
    id: i64,
    stage: &str,
    percent: Option<u8>,
    message: Option<&str>,
    now: i64,
) -> Result<store::UpdateJob, ControlError> {
    if id <= 0 {
        return Err(ControlError::UpdateInvalid(
            "update job id must be positive".to_string(),
        ));
    }
    let stage = update_job::single_line(stage, update_job::MAX_STAGE_LEN);
    if stage.is_empty() {
        return Err(ControlError::UpdateInvalid(
            "update stage is required".to_string(),
        ));
    }
    if percent.is_some_and(|value| value > 100) {
        return Err(ControlError::UpdateInvalid(
            "update percent must be between 0 and 100".to_string(),
        ));
    }
    let percent = percent.map(i64::from);
    let message = message
        .map(|value| update_job::single_line(value, update_job::MAX_LOG_LEN))
        .filter(|value| !value.is_empty());
    store
        .set_update_job_progress(id, &stage, percent, message.as_deref(), now)?
        .ok_or_else(|| {
            ControlError::UpdateInvalid(format!("update job {id} does not exist or is not active"))
        })
}

fn abort_update_check_request(
    store: &mut store::Store,
    config: &config::Config,
    cause: ControlError,
    now: i64,
) -> ControlError {
    match fail_update_check(store, config, &cause.to_string(), now) {
        Ok(_) => cause,
        Err(cleanup) => ControlError::UpdateInvalid(format!("{cause}; cleanup: {cleanup}")),
    }
}

/// Queue a helper-backed latest-version check for the root dashboard.
pub fn request_update_check(
    store: &mut store::Store,
    config: &config::Config,
    actor: Option<i64>,
    now: i64,
) -> Result<store::UpdateCheck, ControlError> {
    if store.active_update_job()?.is_some() {
        return Err(ControlError::UpdateConflict(
            "an update job is active; wait for it to finish".to_string(),
        ));
    }
    let Some(check) = store.begin_update_check(now)? else {
        return Err(ControlError::UpdateConflict(
            "a latest-version check is already in progress; wait for it to finish".to_string(),
        ));
    };
    if let Err(error) = audit_global(
        store,
        actor,
        "update.check.request",
        "latest release check requested",
        now,
    ) {
        return Err(abort_update_check_request(store, config, error, now));
    }
    if let Err(error) = queue::request_update_check(&config.run_dir) {
        return Err(abort_update_check_request(store, config, error.into(), now));
    }
    Ok(check)
}

/// Record the latest published version from a successful helper check.
pub fn complete_update_check(
    store: &mut store::Store,
    config: &config::Config,
    latest_version: &str,
    now: i64,
) -> Result<store::UpdateCheck, ControlError> {
    let latest =
        update_job::validate_version(latest_version).map_err(ControlError::UpdateInvalid)?;
    let Some(check) = store.complete_update_check(&latest, now)? else {
        return Err(ControlError::UpdateInvalid(
            "no active update check to complete".to_string(),
        ));
    };
    let mut detail = format!("latest version {latest}");
    if let Err(error) = queue::remove_update_check_request(&config.run_dir) {
        detail.push_str(&format!(
            " marker_cleanup_error {}",
            update_job::single_line(&error.to_string(), 128)
        ));
    }
    let detail = update_job::single_line(&detail, update_job::MAX_ERROR_LEN);
    audit_global(store, None, "update.check.complete", &detail, now)?;
    Ok(check)
}

/// Record a failed latest-version check, preserving the last known version.
pub fn fail_update_check(
    store: &mut store::Store,
    config: &config::Config,
    error: &str,
    now: i64,
) -> Result<store::UpdateCheck, ControlError> {
    let detail = update_job::single_line(error, update_job::MAX_ERROR_LEN);
    let detail = if detail.is_empty() {
        "latest-version check failed".to_string()
    } else {
        detail
    };
    let Some(check) = store.fail_update_check(&detail, now)? else {
        return Err(ControlError::UpdateInvalid(
            "no active update check to fail".to_string(),
        ));
    };
    let mut audit_detail = format!("latest-version check failed: {detail}");
    if let Err(error) = queue::remove_update_check_request(&config.run_dir) {
        audit_detail.push_str(&format!(
            " marker_cleanup_error {}",
            update_job::single_line(&error.to_string(), 128)
        ));
    }
    let audit_detail = update_job::single_line(&audit_detail, update_job::MAX_ERROR_LEN);
    audit_global(store, None, "update.check.failed", &audit_detail, now)?;
    Ok(check)
}

/// Mark a check left running by an interrupted helper as failed.
pub fn recover_stale_update_check(store: &mut store::Store, now: i64) -> Result<(), ControlError> {
    let detail = "latest-version check was interrupted";
    if let Some(check) = store.fail_stale_update_check(detail, now)? {
        let total = format!(
            "{detail} (started_at {})",
            check
                .started_at
                .map(|time| time.to_string())
                .unwrap_or_else(|| "unknown".to_string())
        );
        let total = update_job::single_line(&total, update_job::MAX_ERROR_LEN);
        audit_global(store, None, "update.check.failed", &total, now)?;
    }
    Ok(())
}

/// Record the final status of an update job from the updater worker.
#[allow(clippy::too_many_arguments)]
pub fn record_update_result(
    store: &mut store::Store,
    config: &config::Config,
    id: i64,
    status: &str,
    stage: &str,
    backup_dir: &str,
    error: &str,
    now: i64,
) -> Result<store::UpdateJob, ControlError> {
    if id <= 0 {
        return Err(ControlError::UpdateInvalid(
            "update job id must be positive".to_string(),
        ));
    }
    if !matches!(status, "completed" | "failed") {
        return Err(ControlError::UpdateInvalid(
            "update job status must be completed or failed".to_string(),
        ));
    }
    let stage = {
        let value = update_job::single_line(stage, update_job::MAX_STAGE_LEN);
        if value.is_empty() {
            status.to_string()
        } else {
            value
        }
    };
    let backup_dir =
        update_job::validate_backup_dir(backup_dir).map_err(ControlError::UpdateInvalid)?;
    let error = update_job::single_line(error, update_job::MAX_ERROR_LEN);
    let job = store
        .finish_update_job(id, status, &stage, &backup_dir, &error, now)?
        .ok_or_else(|| {
            ControlError::UpdateInvalid(format!(
                "update job {id} does not exist or is already finished"
            ))
        })?;
    let action = if status == "completed" {
        "update.complete"
    } else {
        "update.failed"
    };
    let mut detail = format!("job {id} version {} status {status}", job.target_version);
    if !job.backup_dir.is_empty() {
        detail.push_str(&format!(" backup {}", job.backup_dir));
    }
    if !job.error.is_empty() {
        detail.push_str(&format!(" error {}", job.error));
    }
    if let Err(error) = queue::remove_update_request(&config.run_dir) {
        detail.push_str(&format!(
            " marker_cleanup_error {}",
            update_job::single_line(&error.to_string(), 128)
        ));
    }
    let detail = update_job::single_line(&detail, update_job::MAX_ERROR_LEN);
    audit_global(store, None, action, &detail, now)?;
    Ok(job)
}

fn require_php(config: &config::Config, php: &str) -> Result<(), ControlError> {
    if config.php_versions.iter().any(|version| version == php) {
        Ok(())
    } else {
        Err(ControlError::Hosting(hosting::HostingError::Php(
            php.to_string(),
        )))
    }
}

/// Reject concurrent backup/restore jobs for one user.
fn reject_active_backup(store: &store::Store, user_id: i64) -> Result<(), ControlError> {
    if store.active_account_backup(user_id)?.is_some() {
        return Err(store::StoreError::BackupJobActive(user_id).into());
    }
    Ok(())
}

/// Queue a full account backup (home files plus every active database).
pub fn create_account_backup(
    store: &mut store::Store,
    config: &config::Config,
    user_id: i64,
    actor: Option<i64>,
    now: i64,
) -> Result<store::AccountBackup, ControlError> {
    hosting::validate_id(user_id)?;
    reject_active_rename(store, user_id)?;
    let user = store
        .user(user_id)?
        .ok_or(ControlError::MissingUser(user_id))?;
    if matches!(user.state.as_str(), "deleting" | "deleted") {
        return Err(ControlError::Feature(
            "deleted users cannot be backed up".to_string(),
        ));
    }
    reject_active_backup(store, user_id)?;
    let job = store.create_account_backup(user_id, "backup", "", now)?;
    queue::enqueue(&config.run_dir, user_id)?;
    audit(
        store,
        actor,
        user_id,
        "backup.create",
        &format!("job {}", job.id),
        now,
    )?;
    Ok(job)
}

/// Queue restore/import of a full account archive.
///
/// Exactly one of `backup_id` (an existing completed backup row) or
/// `archive_path` (a relative file path under the user's home, for example an
/// uploaded export) is required. Restore is destructive and requires
/// `confirm = true`.
#[allow(clippy::too_many_arguments)]
pub fn restore_account_backup(
    store: &mut store::Store,
    config: &config::Config,
    user_id: i64,
    backup_id: Option<i64>,
    archive_path: Option<&str>,
    confirm: bool,
    actor: Option<i64>,
    now: i64,
) -> Result<store::AccountBackup, ControlError> {
    hosting::validate_id(user_id)?;
    reject_active_rename(store, user_id)?;
    let user = store
        .user(user_id)?
        .ok_or(ControlError::MissingUser(user_id))?;
    if matches!(user.state.as_str(), "deleting" | "deleted") {
        return Err(ControlError::Feature(
            "deleted users cannot be restored".to_string(),
        ));
    }
    if !confirm {
        return Err(ControlError::Feature(
            "restore requires confirm=true".to_string(),
        ));
    }
    reject_active_backup(store, user_id)?;
    let source = match (backup_id, archive_path) {
        (Some(id), None) => {
            if id <= 0 {
                return Err(ControlError::Feature("backup_id is invalid".to_string()));
            }
            let backup = store
                .account_backup(id)?
                .filter(|job| job.user_id == user_id)
                .ok_or_else(|| ControlError::Feature("backup does not exist".to_string()))?;
            if backup.operation != "backup" || backup.status != "completed" {
                return Err(ControlError::Feature(
                    "backup_id must reference a completed backup".to_string(),
                ));
            }
            backup.archive_path
        }
        (None, Some(path)) => backups::normalize_archive_path(path)?,
        (Some(_), Some(_)) => {
            return Err(ControlError::Feature(
                "provide exactly one of backup_id or archive_path".to_string(),
            ))
        }
        (None, None) => {
            return Err(ControlError::Feature(
                "provide backup_id or archive_path".to_string(),
            ))
        }
    };
    let job = store.create_account_backup(user_id, "restore", &source, now)?;
    queue::enqueue(&config.run_dir, user_id)?;
    audit(
        store,
        actor,
        user_id,
        "backup.restore",
        &format!("job {} source {}", job.id, source),
        now,
    )?;
    Ok(job)
}

fn audit(
    store: &mut store::Store,
    actor: Option<i64>,
    user_id: i64,
    action: &str,
    detail: &str,
    now: i64,
) -> Result<(), ControlError> {
    store.audit(actor, Some(user_id), action, detail, now)?;
    Ok(())
}

fn audit_global(
    store: &mut store::Store,
    actor: Option<i64>,
    action: &str,
    detail: &str,
    now: i64,
) -> Result<(), ControlError> {
    store.audit(actor, None, action, detail, now)?;
    Ok(())
}
