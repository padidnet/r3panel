//! Hosting-user mutations shared by the CLI and HTTP API.
//!
//! HTTP authorization, CSRF, idempotency and JSON stay at the edges. These
//! functions own validation, state changes, queueing, re-reads and audit rows,
//! so the two front ends cannot drift.

use std::fmt;
use std::io;

use crate::{
    accounts, config, cron, databases, domains, hosting, keys, queue, quota, store, token,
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
    /// Cron job disappeared.
    MissingCron(i64),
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
            Self::MissingCron(id) => write!(f, "cron job {id} does not exist"),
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

/// Create and queue a hosting user.
pub fn create_user(
    store: &mut store::Store,
    config: &config::Config,
    new: &store::NewUser,
    password_hash: &str,
    actor: Option<i64>,
    now: i64,
) -> Result<store::User, ControlError> {
    hosting::validate_username(&new.username)?;
    hosting::validate_php(&new.php)?;
    require_php(config, &new.php)?;
    quorum_role(&new.role)?;
    quota::validate(new.quota_mb)?;
    let user = store.add_user(new, password_hash, now, config.id_base, &config.user_root)?;
    store.set_state(user.id, hosting::State::Starting, now)?;
    queue::enqueue(&config.run_dir, user.id)?;
    let user = store
        .user(user.id)?
        .ok_or(ControlError::MissingUser(user.id))?;
    audit(store, actor, user.id, "user.create", &user.username, now)?;
    Ok(user)
}

fn quorum_role(role: &str) -> Result<(), hosting::HostingError> {
    if role == "root" || role == "user" {
        Ok(())
    } else {
        Err(hosting::HostingError::Role(role.to_string()))
    }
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
        None => owner.php,
    };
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
    if store.user(user_id)?.is_none() {
        return Err(ControlError::MissingUser(user_id));
    }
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
    actor: Option<i64>,
    now: i64,
) -> Result<store::UserDatabase, ControlError> {
    hosting::validate_id(user_id)?;
    let owner = store
        .user(user_id)?
        .ok_or(ControlError::MissingUser(user_id))?;
    let name = databases::validate_name(&owner.username, name)?;
    let database = store.add_user_database(user_id, &name, now)?;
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
    if store.user(user_id)?.is_none() {
        return Err(ControlError::MissingUser(user_id));
    }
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
