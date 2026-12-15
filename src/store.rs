//! Panel state in SQLite with WAL.
//!
//! One writer, short transactions, foreign keys on. The database holds panel
//! state only: hosting users, domains, databases, keys, cron jobs, sessions,
//! audit and idempotency. It holds no application passwords.
//!
//! A hosting user is keyed by an immutable numeric id; usernames are changeable
//! labels and are never used as a system key.

use std::fmt;
use std::path::Path;

use rusqlite::{params, Connection, ErrorCode, OptionalExtension, Row};

use crate::hosting;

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
const SCHEMA_VERSION: i64 = 11;

/// A hosting user as stored in the panel database (without password material).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct User {
    /// Immutable user id; also the Unix uid and gid.
    pub id: i64,
    /// Immutable login and OS account name.
    pub username: String,
    /// Optional human-friendly display label.
    pub display_name: String,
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
    /// When the user was created.
    pub created_at: i64,
}

/// A hosting user to insert.
#[derive(Debug, Clone)]
pub struct NewUser {
    /// Immutable login and OS account name.
    pub username: String,
    /// Optional human-friendly display label.
    pub display_name: String,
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
    /// Web root relative to the user's home, for example `public_html`.
    pub web_path: String,
    /// PHP version used by this domain's FPM pool.
    pub php: String,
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
            // New databases start directly at the current consolidated schema.
            self.conn.execute_batch(SCHEMA_V9)?;
            self.conn.execute_batch(SCHEMA_V10)?;
            self.conn.execute_batch(SCHEMA_V11)?;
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
                 (id, username, display_name, password_hash, role, disabled, root,
                  php, state, quota_mb, quota_inodes, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, 0, ?6, ?7, 'stopped', ?8, 0, ?9, ?9)",
            params![
                id,
                new.username,
                new.display_name,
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
                "SELECT id, username, display_name, role, disabled, root, php,
                        state, quota_mb, quota_inodes, deleted_at, created_at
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
                "SELECT id, username, display_name, role, disabled, root, php,
                        state, quota_mb, quota_inodes, deleted_at, created_at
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
            "SELECT id, username, display_name, role, disabled, root, php, state,
                    quota_mb, quota_inodes, deleted_at, created_at
               FROM users ORDER BY username",
        )?;
        let rows = statement.query_map([], row_to_user)?;
        let mut users = Vec::new();
        for row in rows {
            users.push(row?);
        }
        Ok(users)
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
                    updated_at = ?2
              WHERE id = ?3",
            params![state.as_str(), now, id],
        )?;
        if changed == 0 {
            return Err(StoreError::NotFound(id));
        }
        Ok(())
    }

    /// Users whose retention period has expired.
    pub fn expired(&self, now: i64, retention_days: i64) -> Result<Vec<User>, StoreError> {
        let cutoff = now - retention_days.max(0) * 86_400;
        let mut statement = self.conn.prepare(
            "SELECT id, username, display_name, role, disabled, root, php, state,
                    quota_mb, quota_inodes, deleted_at, created_at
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
        if self.user(user_id)?.is_none() {
            return Err(StoreError::NotFound(user_id));
        }
        let inserted = self.conn.execute(
            "INSERT INTO domains (host, user_id, web_path, php, verify_token)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![host, user_id, web_path, php, token],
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
            "SELECT host, user_id, web_path, php, verify_token, verify_status,
                    verified_at, checked_at, failed_at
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
                "SELECT host, user_id, web_path, php, verify_token, verify_status,
                        verified_at, checked_at, failed_at
                   FROM domains WHERE host = ?1",
                params![host],
                row_to_domain,
            )
            .optional()?)
    }

    /// Update a domain's web path and PHP version.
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
            "SELECT id, user_id, name, state, created_at
               FROM databases WHERE user_id = ?1 ORDER BY id",
        )?;
        let rows = statement.query_map(params![user_id], row_to_database)?;
        let mut databases = Vec::new();
        for row in rows {
            databases.push(row?);
        }
        Ok(databases)
    }

    /// Look up one database row.
    pub fn user_database(&self, id: i64) -> Result<Option<UserDatabase>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, user_id, name, state, created_at
                   FROM databases WHERE id = ?1",
                params![id],
                row_to_database,
            )
            .optional()?)
    }

    /// Request a new custom-named database for a user.
    pub fn add_user_database(
        &mut self,
        user_id: i64,
        name: &str,
        now: i64,
    ) -> Result<UserDatabase, StoreError> {
        if self.user(user_id)?.is_none() {
            return Err(StoreError::NotFound(user_id));
        }
        let inserted = self.conn.execute(
            "INSERT INTO databases (user_id, name, state, created_at)
             VALUES (?1, ?2, 'active', ?3)",
            params![user_id, name, now],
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
        let id: i64 = self.conn.query_row(
            "SELECT id FROM databases WHERE name = ?1",
            params![name],
            |row| row.get(0),
        )?;
        Ok(UserDatabase {
            id,
            user_id,
            name: name.to_string(),
            state: "active".to_string(),
            created_at: now,
        })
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

    /// Remove a cron job from a user. Returns whether a row was removed.
    pub fn remove_cron_job(&mut self, user_id: i64, job_id: i64) -> Result<bool, StoreError> {
        let changed = self.conn.execute(
            "DELETE FROM cron_jobs WHERE id = ?1 AND user_id = ?2",
            params![job_id, user_id],
        )?;
        Ok(changed == 1)
    }
}

pub(crate) fn row_to_user(row: &Row<'_>) -> rusqlite::Result<User> {
    Ok(User {
        id: row.get(0)?,
        username: row.get(1)?,
        display_name: row.get(2)?,
        role: row.get(3)?,
        disabled: row.get::<_, i64>(4)? != 0,
        root: row.get(5)?,
        php: row.get(6)?,
        state: row.get(7)?,
        quota_mb: row.get::<_, i64>(8)? as u64,
        quota_inodes: row.get::<_, i64>(9)? as u64,
        deleted_at: row.get(10)?,
        created_at: row.get(11)?,
    })
}

fn row_to_domain(row: &Row<'_>) -> rusqlite::Result<Domain> {
    Ok(Domain {
        host: row.get(0)?,
        user_id: row.get(1)?,
        web_path: row.get(2)?,
        php: row.get(3)?,
        token: row.get(4)?,
        status: row.get(5)?,
        verified_at: row.get(6)?,
        checked_at: row.get(7)?,
        failed_at: row.get(8)?,
    })
}

fn row_to_database(row: &Row<'_>) -> rusqlite::Result<UserDatabase> {
    Ok(UserDatabase {
        id: row.get(0)?,
        user_id: row.get(1)?,
        name: row.get(2)?,
        state: row.get(3)?,
        created_at: row.get(4)?,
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
