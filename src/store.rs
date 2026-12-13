//! Panel state in SQLite with WAL.
//!
//! One writer, short transactions, foreign keys on. The database holds panel
//! state only: tenants, domains, panel users, sessions and audit records. It
//! holds no application passwords and no webhook secrets.

use std::fmt;
use std::path::Path;

use rusqlite::{params, Connection, ErrorCode, OptionalExtension};

use crate::tenants;

const SCHEMA: &str = include_str!("../migrations/0001.sql");
const SCHEMA_VERSION: i64 = 1;

/// A tenant as stored in the panel database.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tenant {
    /// Tenant slug; primary key and the only variable in every system name.
    pub slug: String,
    /// Unix uid owning the tenant tree.
    pub uid: u32,
    /// Unix gid owning the tenant tree.
    pub gid: u32,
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
}

/// A tenant to insert.
#[derive(Debug, Clone)]
pub struct NewTenant {
    /// Tenant slug.
    pub slug: String,
    /// Absolute tenant root, derived by the caller from the slug.
    pub root: String,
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
    /// No uid is available in the configured range.
    UidExhausted,
    /// The tenant already exists.
    Duplicate(String),
    /// The tenant does not exist.
    NotFound(String),
    /// The database was written by a newer binary.
    NewerSchema(i64),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Sqlite(e) => write!(f, "store: {e}"),
            Self::UidExhausted => write!(f, "store: no free uid in the tenant range"),
            Self::Duplicate(slug) => write!(f, "store: tenant `{slug}` already exists"),
            Self::NotFound(slug) => write!(f, "store: tenant `{slug}` does not exist"),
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
    conn: Connection,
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
        let version = self.schema_version()?;
        if version == 0 {
            self.conn.execute_batch(SCHEMA)?;
        } else if version > SCHEMA_VERSION {
            return Err(StoreError::NewerSchema(version));
        }
        self.schema_version()
    }

    /// Current schema version reported by SQLite.
    pub fn schema_version(&self) -> Result<i64, StoreError> {
        Ok(self
            .conn
            .pragma_query_value(None, "user_version", |row| row.get(0))?)
    }

    /// Insert a tenant, allocating the next uid.
    pub fn add_tenant(
        &mut self,
        new: &NewTenant,
        now: i64,
        uid_floor: u32,
    ) -> Result<Tenant, StoreError> {
        let tx = self.conn.transaction()?;

        let stored: String =
            tx.query_row("SELECT value FROM meta WHERE key = 'next_uid'", [], |row| {
                row.get(0)
            })?;
        let next: u32 = stored.parse().unwrap_or(tenants::UID_MIN);
        let uid = next.max(uid_floor);
        if !(tenants::UID_MIN..=tenants::UID_MAX).contains(&uid) {
            return Err(StoreError::UidExhausted);
        }

        tx.execute(
            "UPDATE meta SET value = ?1 WHERE key = 'next_uid'",
            params![(uid + 1).to_string()],
        )?;

        let inserted = tx.execute(
            "INSERT INTO tenants
                 (slug, uid, gid, root, php, state, quota_mb, quota_inodes, created_at, updated_at)
             VALUES (?1, ?2, ?2, ?3, ?4, 'stopped', ?5, 0, ?6, ?6)",
            params![new.slug, uid, new.root, new.php, new.quota_mb as i64, now],
        );

        match inserted {
            Ok(_) => {}
            Err(rusqlite::Error::SqliteFailure(error, _))
                if error.code == ErrorCode::ConstraintViolation =>
            {
                return Err(StoreError::Duplicate(new.slug.clone()));
            }
            Err(error) => return Err(error.into()),
        }

        tx.commit()?;
        self.tenant(&new.slug)?
            .ok_or_else(|| StoreError::NotFound(new.slug.clone()))
    }

    /// Look up one tenant.
    pub fn tenant(&self, slug: &str) -> Result<Option<Tenant>, StoreError> {
        let tenant = self
            .conn
            .query_row(
                "SELECT slug, uid, gid, root, php, state, quota_mb, quota_inodes
                   FROM tenants WHERE slug = ?1",
                params![slug],
                row_to_tenant,
            )
            .optional()?;
        Ok(tenant)
    }

    /// List all tenants ordered by slug.
    pub fn tenants(&self) -> Result<Vec<Tenant>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT slug, uid, gid, root, php, state, quota_mb, quota_inodes
               FROM tenants ORDER BY slug",
        )?;
        let rows = statement.query_map([], row_to_tenant)?;
        let mut tenants = Vec::new();
        for row in rows {
            tenants.push(row?);
        }
        Ok(tenants)
    }

    /// Change a tenant's lifecycle state.
    pub fn set_state(
        &mut self,
        slug: &str,
        state: tenants::State,
        now: i64,
    ) -> Result<(), StoreError> {
        let changed = self.conn.execute(
            "UPDATE tenants SET state = ?1, updated_at = ?2 WHERE slug = ?3",
            params![state.as_str(), now, slug],
        )?;
        if changed == 0 {
            return Err(StoreError::NotFound(slug.to_string()));
        }
        Ok(())
    }

    /// Number of tenants.
    pub fn count(&self) -> Result<u64, StoreError> {
        let count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM tenants", [], |row| row.get(0))?;
        Ok(count as u64)
    }
}

fn row_to_tenant(row: &rusqlite::Row<'_>) -> rusqlite::Result<Tenant> {
    Ok(Tenant {
        slug: row.get(0)?,
        uid: row.get::<_, i64>(1)? as u32,
        gid: row.get::<_, i64>(2)? as u32,
        root: row.get(3)?,
        php: row.get(4)?,
        state: row.get(5)?,
        quota_mb: row.get::<_, i64>(6)? as u64,
        quota_inodes: row.get::<_, i64>(7)? as u64,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_db(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("r3panel-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("state.db")
    }

    fn open(name: &str) -> Store {
        let path = temp_db(name);
        let mut store = Store::open(&path).unwrap();
        store.migrate().unwrap();
        store
    }

    fn new_tenant(slug: &str) -> NewTenant {
        NewTenant {
            slug: slug.to_string(),
            root: format!("/srv/r3/{slug}"),
            php: "8.2".to_string(),
            quota_mb: 512,
        }
    }

    #[test]
    fn schema_is_applied_once() {
        let mut store = open("schema");
        assert_eq!(store.schema_version().unwrap(), 1);
        assert_eq!(store.migrate().unwrap(), 1);
    }

    #[test]
    fn add_and_read_tenant() {
        let mut store = open("add");
        let tenant = store.add_tenant(&new_tenant("shop"), 1, 30_000).unwrap();
        assert_eq!(tenant.slug, "shop");
        assert_eq!(tenant.uid, 30_000);
        assert_eq!(tenant.state, "stopped");
        assert_eq!(tenant.quota_mb, 512);
        assert_eq!(store.count().unwrap(), 1);
    }

    #[test]
    fn duplicate_tenant_is_rejected() {
        let mut store = open("duplicate");
        store.add_tenant(&new_tenant("shop"), 1, 30_000).unwrap();
        let error = store
            .add_tenant(&new_tenant("shop"), 2, 30_000)
            .unwrap_err();
        assert!(matches!(error, StoreError::Duplicate(_)));
    }

    #[test]
    fn invalid_slugs_are_rejected_by_the_database() {
        let mut store = open("invalid");
        for slug in ["Shop", "../etc", "a", "-shop"] {
            assert!(
                store.add_tenant(&new_tenant(slug), 1, 30_000).is_err(),
                "{slug}"
            );
        }
    }

    #[test]
    fn state_changes_are_persisted() {
        let mut store = open("state");
        store.add_tenant(&new_tenant("shop"), 1, 30_000).unwrap();
        store.set_state("shop", tenants::State::Running, 2).unwrap();
        assert_eq!(store.tenant("shop").unwrap().unwrap().state, "running");
        assert!(matches!(
            store.set_state("missing", tenants::State::Running, 3),
            Err(StoreError::NotFound(_))
        ));
    }

    #[test]
    fn uid_floor_is_honoured() {
        let mut store = open("uid-floor");
        let tenant = store.add_tenant(&new_tenant("shop"), 1, 42_000).unwrap();
        assert_eq!(tenant.uid, 42_000);
    }
}
