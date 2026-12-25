//! Hosting-user mutations shared by the CLI and HTTP API.
//!
//! HTTP authorization, CSRF, idempotency and JSON stay at the edges. These
//! functions own validation, state changes, queueing, re-reads and audit rows,
//! so the two front ends cannot drift.

use std::fmt;
use std::io;

use crate::{
    accounts, auth, config, cron, databases, domains, hosting, keys, os_password, packages, queue,
    quota, secrets, store, token, tokens, update_job,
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
}

impl fmt::Display for ControlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Hosting(error) => write!(f, "{error}"),
            Self::Domain(error) => write!(f, "{error}"),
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
    Ok(packages::resolve(
        user.quota_mb,
        user.quota_inodes,
        &user.php,
        package.as_ref(),
        &overrides,
    ))
}

fn enforce_count_limit(current: usize, limit: u32, resource: &str) -> Result<(), ControlError> {
    if limit > 0 && current >= limit as usize {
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
    if store.user(id)?.is_none() {
        return Err(ControlError::MissingUser(id));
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

/// Bind and queue a hostname to a user's web path.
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
    hosting::validate_id(user_id)?;
    reject_active_rename(store, user_id)?;
    let owner = store
        .user(user_id)?
        .ok_or(ControlError::MissingUser(user_id))?;
    let host = domains::normalize(host)?;
    let web_path = match web_path {
        Some(path) => domains::normalize_web_path(path)?,
        None => domains::DEFAULT_WEB_PATH.to_string(),
    };
    let php = match php {
        Some(version) => {
            hosting::validate_php(version)?;
            require_php(config, version)?;
            version.to_string()
        }
        None => owner.php.clone(),
    };
    let limits = effective_limits(store, &owner)?;
    let domain_count = store
        .domains()?
        .into_iter()
        .filter(|domain| domain.user_id == user_id && domain.host != host)
        .count();
    enforce_count_limit(domain_count, limits.max_domains, "domains")?;
    let token = token::random_hex(32)?;
    match store.add_domain(&host, user_id, &web_path, &php, &token) {
        Ok(()) => {}
        Err(store::StoreError::DuplicateDomain(_))
            if store.domain_owner(&host)? == Some(user_id)
                && store
                    .domain(&host)?
                    .is_some_and(|domain| domain.web_path == web_path && domain.php == php) => {}
        Err(error) => return Err(error.into()),
    }
    queue::enqueue(&config.run_dir, user_id)?;
    let domain = store
        .domain(&host)?
        .ok_or_else(|| ControlError::MissingDomain(host.clone()))?;
    audit(store, actor, user_id, "domain.add", &host, now)?;
    Ok(domain)
}

/// Update a domain's web path and/or PHP version.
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
    hosting::validate_id(user_id)?;
    reject_active_rename(store, user_id)?;
    let host = domains::normalize(host)?;
    let current = store
        .domain(&host)?
        .filter(|domain| domain.user_id == user_id)
        .ok_or_else(|| ControlError::MissingDomain(host.clone()))?;
    let web_path = match web_path {
        Some(path) => domains::normalize_web_path(path)?,
        None => current.web_path,
    };
    let php = match php {
        Some(version) => {
            hosting::validate_php(version)?;
            require_php(config, version)?;
            version.to_string()
        }
        None => current.php,
    };
    store.update_domain(&host, user_id, &web_path, &php)?;
    queue::enqueue(&config.run_dir, user_id)?;
    let domain = store
        .domain(&host)?
        .ok_or_else(|| ControlError::MissingDomain(host.clone()))?;
    audit(store, actor, user_id, "domain.update", &host, now)?;
    Ok(domain)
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
    let active_databases = store
        .user_databases(user_id)?
        .into_iter()
        .filter(|database| database.state == "active")
        .count();
    enforce_count_limit(active_databases, limits.max_databases, "databases")?;
    let name = databases::validate_name(&owner.username, name)?;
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
    let current = store
        .cron_job(user_id, job_id)?
        .ok_or(ControlError::MissingCron(job_id))?;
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
    now: i64,
) -> Result<store::UpdateJob, ControlError> {
    let version =
        update_job::validate_version(target_version).map_err(ControlError::UpdateInvalid)?;
    let job = match store.add_update_job(&version, now) {
        Ok(job) => job,
        Err(store::StoreError::UpdateJobActive) => {
            return Err(ControlError::UpdateConflict(
                "an update job is already active; wait for it to finish".to_string(),
            ));
        }
        Err(error) => return Err(error.into()),
    };
    if let Err(error) = audit_global(
        store,
        None,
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
