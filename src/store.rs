//! Panel state in SQLite with WAL.
//!
//! One writer, short transactions, foreign keys on. The database holds panel
//! state only: tenants, domains, panel users, sessions and audit records. It
//! holds no application passwords.
//!
//! Tenants are keyed by an immutable numeric id; usernames are changeable
//! labels and are never used as a system key.

use std::fmt;
use std::path::Path;

use rusqlite::{params, Connection, ErrorCode, OptionalExtension};

use crate::tenants;

const SCHEMA_V1: &str = include_str!("../migrations/0001.sql");
const SCHEMA_V2: &str = include_str!("../migrations/0002.sql");
const SCHEMA_V3: &str = include_str!("../migrations/0003.sql");
const SCHEMA_V4: &str = include_str!("../migrations/0004.sql");
const SCHEMA_V5: &str = include_str!("../migrations/0005.sql");
const SCHEMA_V6: &str = include_str!("../migrations/0006.sql");
const SCHEMA_V7: &str = include_str!("../migrations/0007.sql");
const SCHEMA_V8: &str = include_str!("../migrations/0008.sql");
const SCHEMA_VERSION: i64 = 8;

/// A tenant as stored in the panel database.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tenant {
    /// Immutable tenant id; also the Unix uid and gid.
    pub id: i64,
    /// Changeable display label.
    pub username: String,
    /// Absolute path of the tenant tree.
    pub root: String,
    /// PHP version, for example `8.2`.
    pub php: String,
    /// Lifecycle state, see [`tenants::State`].
    pub state: String,
    /// Soft quota in MiB; zero means unlimited.
    pub quota_mb: u64,
    /// Inode quota; zero means unlimited.
    pub quota_inodes: u64,
    /// When the tenant entered `deleted`; absent in every other state.
    pub deleted_at: Option<i64>,
}

/// A hostname binding and its verification state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Domain {
    /// Canonical hostname.
    pub host: String,
    /// Tenant that claims the hostname.
    pub tenant_id: i64,
    /// Public DNS TXT token.
    pub token: String,
    /// `pending` or `verified`; advisory only, the map trusts the helper store.
    pub status: String,
    /// When the helper last verified the token.
    pub verified_at: Option<i64>,
    /// When the helper last attempted verification.
    pub checked_at: Option<i64>,
    /// When re-validation started failing (advisory).
    pub failed_at: Option<i64>,
}

/// One tenant SSH public key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TenantKey {
    /// Immutable key id.
    pub id: i64,
    /// Tenant that owns the key.
    pub tenant_id: i64,
    /// Changeable label, unique per tenant.
    pub name: String,
    /// Canonical OpenSSH public-key line.
    pub public_key: String,
    /// `SHA256:<base64>` fingerprint.
    pub fingerprint: String,
    /// When the key was added.
    pub created_at: i64,
}

/// A tenant to insert.
#[derive(Debug, Clone)]
pub struct NewTenant {
    /// Changeable display label.
    pub username: String,
    /// PHP version.
    pub php: String,
    /// Soft quota in MiB.
    pub quota_mb: u64,
}

/// Store error.
#[derive(Debug)]
pub enum StoreError {
    /// SQLite reported an error.
    Sqlite(rusqlite::Error),
    /// No id is available in the configured range.
    IdExhausted,
    /// The tenant id already exists.
    DuplicateId(i64),
    /// The username is already taken.
    DuplicateUsername(String),
    /// The hostname is already bound to a tenant.
    DuplicateDomain(String),
    /// The key name is already used by this tenant.
    DuplicateKeyName(String),
    /// The public key is already installed for this tenant.
    DuplicateKey(String),
    /// The tenant does not exist.
    NotFound(i64),
    /// The tenant root path could not be represented as UTF-8.
    InvalidRoot,
    /// The database was written by a newer binary.
    NewerSchema(i64),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Sqlite(e) => write!(f, "store: {e}"),
            Self::IdExhausted => write!(f, "store: no free tenant id in the configured range"),
            Self::DuplicateId(id) => write!(f, "store: tenant id {id} already exists"),
            Self::DuplicateUsername(name) => write!(f, "store: username `{name}` already exists"),
            Self::DuplicateDomain(host) => write!(f, "store: domain `{host}` already exists"),
            Self::DuplicateKeyName(name) => write!(f, "store: key name `{name}` already exists"),
            Self::DuplicateKey(fingerprint) => {
                write!(f, "store: key {fingerprint} is already installed")
            }
            Self::NotFound(id) => write!(f, "store: tenant {id} does not exist"),
            Self::InvalidRoot => write!(f, "store: tenant root is not valid UTF-8"),
            Self::NewerSchema(v) => {
                write!(f, "store: database schema {v} is newer than this binary")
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
    pub fn migrate(&mut self) -> Result<i64, StoreError> {
        let mut version = self.schema_version()?;
        if version > SCHEMA_VERSION {
            return Err(StoreError::NewerSchema(version));
        }
        if version == 0 {
            self.conn.execute_batch(SCHEMA_V1)?;
            version = 1;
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
        }
        self.schema_version()
    }

    /// Current schema version reported by SQLite.
    pub fn schema_version(&self) -> Result<i64, StoreError> {
        Ok(self
            .conn
            .pragma_query_value(None, "user_version", |row| row.get(0))?)
    }

    /// Insert a tenant, allocating the next immutable id.
    pub fn add_tenant(
        &mut self,
        new: &NewTenant,
        now: i64,
        id_floor: i64,
        tenant_root: &Path,
    ) -> Result<Tenant, StoreError> {
        let tx = self.conn.transaction()?;

        let stored: String =
            tx.query_row("SELECT value FROM meta WHERE key = 'next_id'", [], |row| {
                row.get(0)
            })?;
        let next: i64 = stored.parse().unwrap_or(tenants::ID_MIN);
        let id = next.max(id_floor);
        tenants::validate_id(id).map_err(|_| StoreError::IdExhausted)?;
        let root = crate::names::tree(tenant_root, id)
            .to_str()
            .ok_or(StoreError::InvalidRoot)?
            .to_string();

        tx.execute(
            "UPDATE meta SET value = ?1 WHERE key = 'next_id'",
            params![(id + 1).to_string()],
        )?;

        let inserted = tx.execute(
            "INSERT INTO tenants
                 (id, username, root, php, state, quota_mb, quota_inodes, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, 'stopped', ?5, 0, ?6, ?6)",
            params![id, new.username, root, new.php, new.quota_mb as i64, now],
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
        self.tenant(id)?.ok_or(StoreError::NotFound(id))
    }

    /// Look up one tenant by id.
    pub fn tenant(&self, id: i64) -> Result<Option<Tenant>, StoreError> {
        let tenant = self
            .conn
            .query_row(
                "SELECT id, username, root, php, state, quota_mb, quota_inodes, deleted_at
                   FROM tenants WHERE id = ?1",
                params![id],
                row_to_tenant,
            )
            .optional()?;
        Ok(tenant)
    }

    /// List all tenants ordered by id.
    pub fn tenants(&self) -> Result<Vec<Tenant>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT id, username, root, php, state, quota_mb, quota_inodes, deleted_at
               FROM tenants ORDER BY id",
        )?;
        let rows = statement.query_map([], row_to_tenant)?;
        let mut tenants = Vec::new();
        for row in rows {
            tenants.push(row?);
        }
        Ok(tenants)
    }

    /// Change the display label of a tenant.
    pub fn rename(&mut self, id: i64, username: &str, now: i64) -> Result<(), StoreError> {
        let changed = self.conn.execute(
            "UPDATE tenants SET username = ?1, updated_at = ?2 WHERE id = ?3",
            params![username, now, id],
        );
        match changed {
            Ok(0) => Err(StoreError::NotFound(id)),
            Ok(_) => Ok(()),
            Err(rusqlite::Error::SqliteFailure(error, _))
                if error.code == ErrorCode::ConstraintViolation =>
            {
                Err(StoreError::DuplicateUsername(username.to_string()))
            }
            Err(error) => Err(error.into()),
        }
    }

    /// Change a tenant's lifecycle state.
    pub fn set_state(
        &mut self,
        id: i64,
        state: tenants::State,
        now: i64,
    ) -> Result<(), StoreError> {
        let changed = self.conn.execute(
            "UPDATE tenants
                SET state = ?1,
                    deleted_at = CASE WHEN ?1 = 'deleted' THEN ?2 ELSE NULL END,
                    updated_at = ?2
              WHERE id = ?3",
            params![state.as_str(), now, id],
        )?;
        if changed == 0 {
            return Err(StoreError::NotFound(id));
        }
        Ok(())
    }

    /// Tenants whose retention period has expired.
    pub fn expired(&self, now: i64, retention_days: i64) -> Result<Vec<Tenant>, StoreError> {
        let cutoff = now - retention_days.max(0) * 86_400;
        let mut statement = self.conn.prepare(
            "SELECT id, username, root, php, state, quota_mb, quota_inodes, deleted_at
               FROM tenants
              WHERE state = 'deleted' AND deleted_at <= ?1
              ORDER BY deleted_at",
        )?;
        let rows = statement.query_map(params![cutoff], row_to_tenant)?;
        let mut tenants = Vec::new();
        for row in rows {
            tenants.push(row?);
        }
        Ok(tenants)
    }

    /// Remove a purged tenant row. Ids are never reused.
    pub fn remove(&mut self, id: i64) -> Result<bool, StoreError> {
        let changed = self
            .conn
            .execute("DELETE FROM tenants WHERE id = ?1", params![id])?;
        Ok(changed == 1)
    }

    /// All SSH keys for a tenant, ordered by id.
    pub fn tenant_keys(&self, tenant_id: i64) -> Result<Vec<TenantKey>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT id, tenant_id, name, public_key, fingerprint, created_at
               FROM tenant_keys WHERE tenant_id = ?1 ORDER BY id",
        )?;
        let rows = statement.query_map(params![tenant_id], row_to_key)?;
        let mut keys = Vec::new();
        for row in rows {
            keys.push(row?);
        }
        Ok(keys)
    }

    /// Install one validated SSH key for a tenant.
    pub fn add_tenant_key(
        &mut self,
        tenant_id: i64,
        name: &str,
        public_key: &str,
        fingerprint: &str,
        now: i64,
    ) -> Result<TenantKey, StoreError> {
        if self.tenant(tenant_id)?.is_none() {
            return Err(StoreError::NotFound(tenant_id));
        }
        let inserted = self.conn.execute(
            "INSERT INTO tenant_keys
                 (tenant_id, name, public_key, fingerprint, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![tenant_id, name, public_key, fingerprint, now],
        );
        match inserted {
            Ok(_) => {}
            Err(rusqlite::Error::SqliteFailure(error, _))
                if error.code == ErrorCode::ConstraintViolation =>
            {
                let name_taken: Option<i64> = self
                    .conn
                    .query_row(
                        "SELECT 1 FROM tenant_keys WHERE tenant_id = ?1 AND name = ?2",
                        params![tenant_id, name],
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
            "SELECT id FROM tenant_keys WHERE tenant_id = ?1 AND name = ?2",
            params![tenant_id, name],
            |row| row.get(0),
        )?;
        Ok(TenantKey {
            id,
            tenant_id,
            name: name.to_string(),
            public_key: public_key.to_string(),
            fingerprint: fingerprint.to_string(),
            created_at: now,
        })
    }

    /// Remove one key from a tenant. Returns whether a row was removed.
    pub fn remove_tenant_key(&mut self, tenant_id: i64, key_id: i64) -> Result<bool, StoreError> {
        let changed = self.conn.execute(
            "DELETE FROM tenant_keys WHERE tenant_id = ?1 AND id = ?2",
            params![tenant_id, key_id],
        )?;
        Ok(changed == 1)
    }

    /// Bind a hostname to a tenant in the pending state.
    pub fn add_domain(
        &mut self,
        host: &str,
        tenant_id: i64,
        token: &str,
    ) -> Result<(), StoreError> {
        if self.tenant(tenant_id)?.is_none() {
            return Err(StoreError::NotFound(tenant_id));
        }
        let inserted = self.conn.execute(
            "INSERT INTO domains (host, tenant_id, verify_token) VALUES (?1, ?2, ?3)",
            params![host, tenant_id, token],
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

    /// Remove a hostname, returning the tenant that owned it.
    pub fn remove_domain(&mut self, host: &str) -> Result<Option<i64>, StoreError> {
        let owner: Option<i64> = self
            .conn
            .query_row(
                "SELECT tenant_id FROM domains WHERE host = ?1",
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

    /// Tenant that owns a hostname, if any.
    pub fn domain_owner(&self, host: &str) -> Result<Option<i64>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT tenant_id FROM domains WHERE host = ?1",
                params![host],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Remove every hostname bound to a tenant; returns how many were removed.
    pub fn remove_domains_for(&mut self, tenant_id: i64) -> Result<usize, StoreError> {
        Ok(self.conn.execute(
            "DELETE FROM domains WHERE tenant_id = ?1",
            params![tenant_id],
        )?)
    }

    /// Every hostname binding, ordered by host.
    pub fn domains(&self) -> Result<Vec<Domain>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT host, tenant_id, verify_token, verify_status, verified_at, checked_at, failed_at
               FROM domains ORDER BY host",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(Domain {
                host: row.get(0)?,
                tenant_id: row.get(1)?,
                token: row.get(2)?,
                status: row.get(3)?,
                verified_at: row.get(4)?,
                checked_at: row.get(5)?,
                failed_at: row.get(6)?,
            })
        })?;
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
                "SELECT host, tenant_id, verify_token, verify_status, verified_at, checked_at, failed_at
                   FROM domains WHERE host = ?1",
                params![host],
                |row| {
                    Ok(Domain {
                        host: row.get(0)?,
                        tenant_id: row.get(1)?,
                        token: row.get(2)?,
                        status: row.get(3)?,
                        verified_at: row.get(4)?,
                        checked_at: row.get(5)?,
                        failed_at: row.get(6)?,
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
}

fn row_to_key(row: &rusqlite::Row<'_>) -> rusqlite::Result<TenantKey> {
    Ok(TenantKey {
        id: row.get(0)?,
        tenant_id: row.get(1)?,
        name: row.get(2)?,
        public_key: row.get(3)?,
        fingerprint: row.get(4)?,
        created_at: row.get(5)?,
    })
}

fn row_to_tenant(row: &rusqlite::Row<'_>) -> rusqlite::Result<Tenant> {
    Ok(Tenant {
        id: row.get(0)?,
        username: row.get(1)?,
        root: row.get(2)?,
        php: row.get(3)?,
        state: row.get(4)?,
        quota_mb: row.get::<_, i64>(5)? as u64,
        quota_inodes: row.get::<_, i64>(6)? as u64,
        deleted_at: row.get(7)?,
    })
}

#[cfg(test)]
#[path = "store/tests.rs"]
mod tests;
