//! Tenant and domain mutations shared by the CLI and HTTP API.
//!
//! HTTP authorization, CSRF, idempotency and JSON stay at the edges. These
//! functions own validation, state changes, queueing, re-reads and audit rows,
//! so the two front ends cannot drift.

use std::fmt;
use std::io;

use crate::{accounts, config, domains, keys, queue, quota, store, tenants, token};

/// Tenant lifecycle operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TenantAction {
    /// Provision or restart.
    Start,
    /// Stop web requests and cron; SFTP and Dufs file access remain.
    Stop,
    /// Soft-delete and queue purge.
    Delete,
}

impl TenantAction {
    fn state(self) -> tenants::State {
        match self {
            Self::Start => tenants::State::Starting,
            Self::Stop => tenants::State::Stopping,
            Self::Delete => tenants::State::Deleting,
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
    /// Tenant validation failed.
    Tenant(tenants::TenantError),
    /// Domain validation failed.
    Domain(domains::DomainError),
    /// Quota validation failed.
    Quota(quota::QuotaError),
    /// SSH key validation failed.
    Key(keys::KeyError),
    /// SQLite failed.
    Store(store::StoreError),
    /// Audit failed.
    Accounts(accounts::AccountError),
    /// Queue or token I/O failed.
    Io(io::Error),
    /// Tenant disappeared.
    MissingTenant(i64),
    /// Domain disappeared.
    MissingDomain(String),
    /// Key disappeared.
    MissingKey(i64),
}

impl fmt::Display for ControlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Tenant(error) => write!(f, "{error}"),
            Self::Domain(error) => write!(f, "{error}"),
            Self::Quota(error) => write!(f, "{error}"),
            Self::Key(error) => write!(f, "{error}"),
            Self::Store(error) => write!(f, "{error}"),
            Self::Accounts(error) => write!(f, "{error}"),
            Self::Io(error) => write!(f, "{error}"),
            Self::MissingTenant(id) => write!(f, "tenant {id} does not exist"),
            Self::MissingDomain(host) => write!(f, "domain {host} does not exist"),
            Self::MissingKey(id) => write!(f, "key {id} does not exist"),
        }
    }
}

impl std::error::Error for ControlError {}

impl From<tenants::TenantError> for ControlError {
    fn from(error: tenants::TenantError) -> Self {
        Self::Tenant(error)
    }
}

impl From<domains::DomainError> for ControlError {
    fn from(error: domains::DomainError) -> Self {
        Self::Domain(error)
    }
}

impl From<keys::KeyError> for ControlError {
    fn from(error: keys::KeyError) -> Self {
        Self::Key(error)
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

/// Create and queue a tenant.
pub fn create_tenant(
    store: &mut store::Store,
    config: &config::Config,
    new: &store::NewTenant,
    actor: Option<i64>,
    now: i64,
) -> Result<store::Tenant, ControlError> {
    tenants::validate_username(&new.username)?;
    tenants::validate_php(&new.php)?;
    quota::validate(new.quota_mb)?;
    let tenant = store.add_tenant(new, now, config.id_base, &config.tenant_root)?;
    store.set_state(tenant.id, tenants::State::Starting, now)?;
    queue::enqueue(&config.run_dir, tenant.id)?;
    let tenant = store
        .tenant(tenant.id)?
        .ok_or(ControlError::MissingTenant(tenant.id))?;
    audit(store, actor, tenant.id, "tenant.create", "", now)?;
    Ok(tenant)
}

/// Change a tenant's display label.
pub fn rename_tenant(
    store: &mut store::Store,
    id: i64,
    username: &str,
    actor: Option<i64>,
    now: i64,
) -> Result<store::Tenant, ControlError> {
    tenants::validate_id(id)?;
    tenants::validate_username(username)?;
    store.rename(id, username, now)?;
    let tenant = store.tenant(id)?.ok_or(ControlError::MissingTenant(id))?;
    audit(store, actor, id, "tenant.rename", username, now)?;
    Ok(tenant)
}

/// Apply a start, stop or delete transition.
pub fn tenant_action(
    store: &mut store::Store,
    config: &config::Config,
    id: i64,
    action: TenantAction,
    actor: Option<i64>,
    now: i64,
) -> Result<store::Tenant, ControlError> {
    tenants::validate_id(id)?;
    if action == TenantAction::Delete {
        store.remove_domains_for(id)?;
    }
    store.set_state(id, action.state(), now)?;
    queue::enqueue(&config.run_dir, id)?;
    let tenant = store.tenant(id)?.ok_or(ControlError::MissingTenant(id))?;
    audit(store, actor, id, "tenant.action", action.as_str(), now)?;
    Ok(tenant)
}

/// Bind and queue a hostname.
pub fn create_domain(
    store: &mut store::Store,
    config: &config::Config,
    tenant_id: i64,
    host: &str,
    actor: Option<i64>,
    now: i64,
) -> Result<store::Domain, ControlError> {
    tenants::validate_id(tenant_id)?;
    if store.tenant(tenant_id)?.is_none() {
        return Err(ControlError::MissingTenant(tenant_id));
    }
    let host = domains::normalize(host)?;
    let token = token::random_hex(32)?;
    match store.add_domain(&host, tenant_id, &token) {
        Ok(()) => {}
        Err(store::StoreError::DuplicateDomain(_))
            if store.domain_owner(&host)? == Some(tenant_id) => {}
        Err(error) => return Err(error.into()),
    }
    queue::enqueue(&config.run_dir, tenant_id)?;
    let domain = store
        .domain(&host)?
        .ok_or_else(|| ControlError::MissingDomain(host.clone()))?;
    audit(store, actor, tenant_id, "domain.add", &host, now)?;
    Ok(domain)
}

/// Queue a DNS verification attempt, returning the canonical host and tenant.
pub fn verify_domain(
    store: &mut store::Store,
    config: &config::Config,
    host: &str,
    actor: Option<i64>,
    now: i64,
) -> Result<(String, i64), ControlError> {
    let host = domains::normalize(host)?;
    let tenant_id = store
        .domain_owner(&host)?
        .ok_or_else(|| ControlError::MissingDomain(host.clone()))?;
    queue::enqueue(&config.run_dir, tenant_id)?;
    audit(store, actor, tenant_id, "domain.verify", &host, now)?;
    Ok((host, tenant_id))
}

/// Unbind a hostname, returning the canonical host and tenant.
pub fn delete_domain(
    store: &mut store::Store,
    config: &config::Config,
    host: &str,
    actor: Option<i64>,
    now: i64,
) -> Result<(String, i64), ControlError> {
    let host = domains::normalize(host)?;
    let tenant_id = store
        .remove_domain(&host)?
        .ok_or_else(|| ControlError::MissingDomain(host.clone()))?;
    queue::enqueue(&config.run_dir, tenant_id)?;
    audit(store, actor, tenant_id, "domain.remove", &host, now)?;
    Ok((host, tenant_id))
}

/// Add a validated SSH public key to a tenant and queue key synchronization.
pub fn add_tenant_key(
    store: &mut store::Store,
    config: &config::Config,
    tenant_id: i64,
    name: &str,
    public_key: &str,
    actor: Option<i64>,
    now: i64,
) -> Result<store::TenantKey, ControlError> {
    tenants::validate_id(tenant_id)?;
    if store.tenant(tenant_id)?.is_none() {
        return Err(ControlError::MissingTenant(tenant_id));
    }
    let name = keys::validate_name(name)?;
    let parsed = keys::parse_public_key(public_key)?;
    let key = store.add_tenant_key(
        tenant_id,
        &name,
        &parsed.canonical,
        &parsed.fingerprint,
        now,
    )?;
    queue::enqueue(&config.run_dir, tenant_id)?;
    audit(
        store,
        actor,
        tenant_id,
        "key.add",
        &format!("{} {}", key.id, key.name),
        now,
    )?;
    Ok(key)
}

/// Remove one SSH key from a tenant and queue key synchronization.
pub fn remove_tenant_key(
    store: &mut store::Store,
    config: &config::Config,
    tenant_id: i64,
    key_id: i64,
    actor: Option<i64>,
    now: i64,
) -> Result<(), ControlError> {
    tenants::validate_id(tenant_id)?;
    if !store.remove_tenant_key(tenant_id, key_id)? {
        return Err(ControlError::MissingKey(key_id));
    }
    queue::enqueue(&config.run_dir, tenant_id)?;
    audit(
        store,
        actor,
        tenant_id,
        "key.remove",
        &key_id.to_string(),
        now,
    )?;
    Ok(())
}

fn audit(
    store: &mut store::Store,
    actor: Option<i64>,
    tenant_id: i64,
    action: &str,
    detail: &str,
    now: i64,
) -> Result<(), ControlError> {
    store.audit(actor, Some(tenant_id), action, detail, now)?;
    Ok(())
}
