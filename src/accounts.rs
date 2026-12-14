//! Panel users, sessions, audit and idempotency.
//!
//! All SQL for the authentication state lives here; password verification and
//! token generation live in [`crate::auth`]. The panel user is not a tenant and
//! never receives a tenant uid.

use std::fmt;

use rusqlite::{params, ErrorCode, OptionalExtension, Row};

use crate::store::Store;

/// A panel user, without password material.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct User {
    /// Immutable user id.
    pub id: i64,
    /// Login name.
    pub username: String,
    /// `root` (all tenants) or `user` (assigned tenants only).
    pub role: String,
    /// Disabled users cannot log in and lose their sessions.
    pub disabled: bool,
}

/// A live session joined with its user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    /// Session owner.
    pub user: User,
    /// Per-session CSRF token.
    pub csrf: Vec<u8>,
    /// Idle deadline.
    pub expires_at: i64,
    /// Absolute deadline.
    pub absolute_expires_at: i64,
}

/// Aggregate counters for one throttle table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThrottleCounters {
    /// Active keys inside the window.
    pub tracked: i64,
    /// Active keys at or above the limit.
    pub blocked: i64,
    /// Sum of failures across active keys.
    pub failures: i64,
}

/// Account store error.
#[derive(Debug)]
pub enum AccountError {
    /// SQLite reported an error.
    Sqlite(rusqlite::Error),
    /// The login name is taken.
    DuplicateUsername,
    /// No such panel user.
    UnknownUser(String),
    /// No such tenant.
    UnknownTenant(i64),
    /// Refusing to disable the last enabled root.
    LastRoot,
    /// The requested role is not `root` or `user`.
    InvalidRole,
}

impl fmt::Display for AccountError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Sqlite(error) => write!(f, "accounts: {error}"),
            Self::DuplicateUsername => write!(f, "accounts: username already exists"),
            Self::UnknownUser(name) => write!(f, "accounts: user `{name}` does not exist"),
            Self::UnknownTenant(id) => write!(f, "accounts: tenant {id} does not exist"),
            Self::LastRoot => write!(f, "accounts: refusing to disable the last root user"),
            Self::InvalidRole => write!(f, "accounts: role must be `root` or `user`"),
        }
    }
}

impl std::error::Error for AccountError {}

impl From<rusqlite::Error> for AccountError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Sqlite(error)
    }
}

fn row_user(row: &Row<'_>) -> rusqlite::Result<User> {
    Ok(User {
        id: row.get(0)?,
        username: row.get(1)?,
        role: row.get(2)?,
        disabled: row.get::<_, i64>(3)? != 0,
    })
}

impl Store {
    /// Insert a panel user.
    pub fn create_user(
        &mut self,
        username: &str,
        password_hash: &str,
        role: &str,
        now: i64,
    ) -> Result<User, AccountError> {
        let inserted = self.conn.execute(
            "INSERT INTO users (username, password_hash, role, created_at)
             VALUES (?1, ?2, ?3, ?4)",
            params![username, password_hash, role, now],
        );
        match inserted {
            Ok(_) => {}
            Err(rusqlite::Error::SqliteFailure(error, _))
                if error.code == ErrorCode::ConstraintViolation =>
            {
                return Err(AccountError::DuplicateUsername);
            }
            Err(error) => return Err(error.into()),
        }
        Ok(self
            .user_by_name(username)?
            .ok_or_else(|| AccountError::UnknownUser(username.to_string()))?
            .0)
    }

    /// Look up a user and password hash by login name.
    pub fn user_by_name(&self, username: &str) -> Result<Option<(User, String)>, AccountError> {
        let row = self
            .conn
            .query_row(
                "SELECT id, username, role, disabled, password_hash
                   FROM users WHERE username = ?1",
                params![username],
                |row| Ok((row_user(row)?, row.get(4)?)),
            )
            .optional()?;
        Ok(row)
    }

    /// Look up a user by id.
    pub fn user(&self, id: i64) -> Result<Option<User>, AccountError> {
        let row = self
            .conn
            .query_row(
                "SELECT id, username, role, disabled FROM users WHERE id = ?1",
                params![id],
                row_user,
            )
            .optional()?;
        Ok(row)
    }

    /// All panel users, ordered by login name.
    pub fn users(&self) -> Result<Vec<User>, AccountError> {
        let mut statement = self
            .conn
            .prepare("SELECT id, username, role, disabled FROM users ORDER BY username")?;
        let rows = statement.query_map([], row_user)?;
        let mut users = Vec::new();
        for row in rows {
            users.push(row?);
        }
        Ok(users)
    }

    /// Replace a user's password hash and revoke every session they hold.
    pub fn set_password(&mut self, username: &str, hash: &str) -> Result<(), AccountError> {
        let Some((user, _)) = self.user_by_name(username)? else {
            return Err(AccountError::UnknownUser(username.to_string()));
        };
        self.conn.execute(
            "UPDATE users SET password_hash = ?2 WHERE id = ?1",
            params![user.id, hash],
        )?;
        self.conn
            .execute("DELETE FROM sessions WHERE user_id = ?1", params![user.id])?;
        Ok(())
    }

    /// Change a user's role, refusing to demote the last enabled root.
    pub fn set_role(&mut self, username: &str, role: &str) -> Result<(), AccountError> {
        if role != "root" && role != "user" {
            return Err(AccountError::InvalidRole);
        }
        let Some((user, _)) = self.user_by_name(username)? else {
            return Err(AccountError::UnknownUser(username.to_string()));
        };
        if user.role == "root" && role != "root" && !user.disabled {
            let roots: i64 = self.conn.query_row(
                "SELECT COUNT(*) FROM users WHERE role = 'root' AND disabled = 0",
                [],
                |row| row.get(0),
            )?;
            if roots <= 1 {
                return Err(AccountError::LastRoot);
            }
        }
        self.conn.execute(
            "UPDATE users SET role = ?2 WHERE id = ?1",
            params![user.id, role],
        )?;
        Ok(())
    }

    /// Enable or disable a user. Disabling drops all of their sessions.
    pub fn set_disabled(&mut self, username: &str, disabled: bool) -> Result<(), AccountError> {
        let Some((user, _)) = self.user_by_name(username)? else {
            return Err(AccountError::UnknownUser(username.to_string()));
        };
        if disabled && !user.disabled && user.role == "root" {
            let roots: i64 = self.conn.query_row(
                "SELECT COUNT(*) FROM users WHERE role = 'root' AND disabled = 0",
                [],
                |row| row.get(0),
            )?;
            if roots <= 1 {
                return Err(AccountError::LastRoot);
            }
        }
        self.conn.execute(
            "UPDATE users SET disabled = ?2 WHERE id = ?1",
            params![user.id, disabled as i64],
        )?;
        if disabled {
            self.conn
                .execute("DELETE FROM sessions WHERE user_id = ?1", params![user.id])?;
        }
        Ok(())
    }

    /// Assign a tenant to a user; assigning twice is a no-op.
    pub fn grant_tenant(&mut self, username: &str, tenant_id: i64) -> Result<(), AccountError> {
        let Some((user, _)) = self.user_by_name(username)? else {
            return Err(AccountError::UnknownUser(username.to_string()));
        };
        let exists: Option<i64> = self
            .conn
            .query_row(
                "SELECT 1 FROM tenants WHERE id = ?1",
                params![tenant_id],
                |row| row.get(0),
            )
            .optional()?;
        if exists.is_none() {
            return Err(AccountError::UnknownTenant(tenant_id));
        }
        self.conn.execute(
            "INSERT OR IGNORE INTO user_tenants (user_id, tenant_id) VALUES (?1, ?2)",
            params![user.id, tenant_id],
        )?;
        Ok(())
    }

    /// Remove a tenant assignment.
    pub fn revoke_tenant(&mut self, username: &str, tenant_id: i64) -> Result<(), AccountError> {
        let Some((user, _)) = self.user_by_name(username)? else {
            return Err(AccountError::UnknownUser(username.to_string()));
        };
        self.conn.execute(
            "DELETE FROM user_tenants WHERE user_id = ?1 AND tenant_id = ?2",
            params![user.id, tenant_id],
        )?;
        Ok(())
    }

    /// Tenants assigned to a user.
    pub fn tenant_ids(&self, user_id: i64) -> Result<Vec<i64>, AccountError> {
        let mut statement = self
            .conn
            .prepare("SELECT tenant_id FROM user_tenants WHERE user_id = ?1 ORDER BY tenant_id")?;
        let rows = statement.query_map(params![user_id], |row| row.get(0))?;
        let mut ids = Vec::new();
        for row in rows {
            ids.push(row?);
        }
        Ok(ids)
    }

    /// Does this user hold this tenant assignment?
    pub fn can_access(&self, user_id: i64, tenant_id: i64) -> Result<bool, AccountError> {
        let found: Option<i64> = self
            .conn
            .query_row(
                "SELECT 1 FROM user_tenants WHERE user_id = ?1 AND tenant_id = ?2",
                params![user_id, tenant_id],
                |row| row.get(0),
            )
            .optional()?;
        Ok(found.is_some())
    }

    /// Create a session, pruning expired sessions and keeping five per user.
    pub fn create_session(
        &mut self,
        user_id: i64,
        token_hash: &[u8],
        csrf: &[u8],
        now: i64,
        expires_at: i64,
        absolute_expires_at: i64,
    ) -> Result<(), AccountError> {
        self.conn.execute(
            "DELETE FROM sessions WHERE expires_at <= ?1 OR absolute_expires_at <= ?1",
            params![now],
        )?;
        self.conn.execute(
            "INSERT INTO sessions
                 (token_hash, user_id, csrf, created_at, last_seen_at, expires_at,
                  absolute_expires_at)
             VALUES (?1, ?2, ?3, ?4, ?4, ?5, ?6)",
            params![
                token_hash,
                user_id,
                csrf,
                now,
                expires_at,
                absolute_expires_at
            ],
        )?;
        self.conn.execute(
            "DELETE FROM sessions
              WHERE user_id = ?1
                AND token_hash NOT IN (
                    SELECT token_hash FROM sessions WHERE user_id = ?1
                    ORDER BY created_at DESC, rowid DESC LIMIT 5
                )",
            params![user_id],
        )?;
        Ok(())
    }

    /// Replace a password while keeping one session (the caller's) alive.
    /// Returns the number of other sessions revoked.
    pub fn set_password_keep_session(
        &mut self,
        username: &str,
        hash: &str,
        keep: &[u8],
    ) -> Result<usize, AccountError> {
        let Some((user, _)) = self.user_by_name(username)? else {
            return Err(AccountError::UnknownUser(username.to_string()));
        };
        self.conn.execute(
            "UPDATE users SET password_hash = ?2 WHERE id = ?1",
            params![user.id, hash],
        )?;
        let revoked = self.conn.execute(
            "DELETE FROM sessions WHERE user_id = ?1 AND token_hash <> ?2",
            params![user.id, keep],
        )?;
        Ok(revoked)
    }

    /// Look up a session by token hash.
    pub fn session(&self, token_hash: &[u8]) -> Result<Option<Session>, AccountError> {
        let row = self
            .conn
            .query_row(
                "SELECT u.id, u.username, u.role, u.disabled, s.csrf, s.expires_at,
                        s.absolute_expires_at
                   FROM sessions s JOIN users u ON u.id = s.user_id
                  WHERE s.token_hash = ?1",
                params![token_hash],
                |row| {
                    Ok(Session {
                        user: row_user(row)?,
                        csrf: row.get(4)?,
                        expires_at: row.get(5)?,
                        absolute_expires_at: row.get(6)?,
                    })
                },
            )
            .optional()?;
        Ok(row)
    }

    /// Slide the idle deadline after a successful request.
    pub fn touch_session(
        &mut self,
        token_hash: &[u8],
        now: i64,
        expires_at: i64,
    ) -> Result<(), AccountError> {
        self.conn.execute(
            "UPDATE sessions SET last_seen_at = ?2, expires_at = ?3 WHERE token_hash = ?1",
            params![token_hash, now, expires_at],
        )?;
        Ok(())
    }

    /// Delete one session.
    pub fn delete_session(&mut self, token_hash: &[u8]) -> Result<(), AccountError> {
        self.conn.execute(
            "DELETE FROM sessions WHERE token_hash = ?1",
            params![token_hash],
        )?;
        Ok(())
    }

    /// Delete expired sessions.
    pub fn prune_sessions(&mut self, now: i64) -> Result<(), AccountError> {
        self.conn.execute(
            "DELETE FROM sessions WHERE expires_at <= ?1 OR absolute_expires_at <= ?1",
            params![now],
        )?;
        Ok(())
    }

    /// Is this login name inside an active failure window?
    pub fn login_blocked(
        &self,
        username: &str,
        now: i64,
        window: i64,
        limit: u32,
    ) -> Result<bool, AccountError> {
        let row: Option<(i64, i64)> = self
            .conn
            .query_row(
                "SELECT failures, window_start FROM login_throttle WHERE username = ?1",
                params![username],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        Ok(match row {
            Some((failures, start)) if now - start <= window => failures >= limit as i64,
            _ => false,
        })
    }

    /// Count a failed login, resetting an expired window.
    pub fn login_failed(
        &mut self,
        username: &str,
        now: i64,
        window: i64,
    ) -> Result<(), AccountError> {
        self.conn.execute(
            "DELETE FROM login_throttle WHERE window_start < ?1",
            params![now - window],
        )?;
        self.conn.execute(
            "INSERT INTO login_throttle (username, failures, window_start)
             VALUES (?1, 1, ?2)
             ON CONFLICT(username) DO UPDATE SET
                 failures = CASE WHEN ?2 - window_start > ?3 THEN 1 ELSE failures + 1 END,
                 window_start = CASE WHEN ?2 - window_start > ?3 THEN ?2 ELSE window_start END",
            params![username, now, window],
        )?;
        Ok(())
    }

    /// Clear a login name's failures after a successful login.
    pub fn login_succeeded(&mut self, username: &str) -> Result<(), AccountError> {
        self.conn.execute(
            "DELETE FROM login_throttle WHERE username = ?1",
            params![username],
        )?;
        Ok(())
    }

    /// Delete throttle rows whose window ended before `before`.
    pub fn prune_login_throttle(&mut self, before: i64) -> Result<(), AccountError> {
        self.conn.execute(
            "DELETE FROM login_throttle WHERE window_start < ?1",
            params![before],
        )?;
        Ok(())
    }

    /// Is this source IP inside an active failure window?
    pub fn login_ip_blocked(
        &self,
        ip: &str,
        now: i64,
        window: i64,
        limit: u32,
    ) -> Result<bool, AccountError> {
        let row: Option<(i64, i64)> = self
            .conn
            .query_row(
                "SELECT failures, window_start FROM login_throttle_ip WHERE ip = ?1",
                params![ip],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        Ok(match row {
            Some((failures, start)) if now - start <= window => failures >= limit as i64,
            _ => false,
        })
    }

    /// Count a failed login from a source IP, resetting an expired window.
    pub fn login_ip_failed(&mut self, ip: &str, now: i64, window: i64) -> Result<(), AccountError> {
        self.conn.execute(
            "DELETE FROM login_throttle_ip WHERE window_start < ?1",
            params![now - window],
        )?;
        self.conn.execute(
            "INSERT INTO login_throttle_ip (ip, failures, window_start)
             VALUES (?1, 1, ?2)
             ON CONFLICT(ip) DO UPDATE SET
                 failures = CASE WHEN ?2 - window_start > ?3 THEN 1 ELSE failures + 1 END,
                 window_start = CASE WHEN ?2 - window_start > ?3 THEN ?2 ELSE window_start END",
            params![ip, now, window],
        )?;
        Ok(())
    }

    /// Delete IP throttle rows whose window ended before `before`.
    pub fn prune_login_ip(&mut self, before: i64) -> Result<(), AccountError> {
        self.conn.execute(
            "DELETE FROM login_throttle_ip WHERE window_start < ?1",
            params![before],
        )?;
        Ok(())
    }

    /// Aggregate counters for active username throttle rows.
    pub fn user_throttle_metrics(
        &self,
        cutoff: i64,
        limit: u32,
    ) -> Result<ThrottleCounters, AccountError> {
        Ok(self.conn.query_row(
            "SELECT COUNT(*), COALESCE(SUM(failures), 0),
                    COALESCE(SUM(CASE WHEN failures >= ?1 THEN 1 ELSE 0 END), 0)
               FROM login_throttle WHERE window_start >= ?2",
            params![limit as i64, cutoff],
            |row| {
                Ok(ThrottleCounters {
                    tracked: row.get(0)?,
                    failures: row.get(1)?,
                    blocked: row.get(2)?,
                })
            },
        )?)
    }

    /// Aggregate counters for active source-address throttle rows.
    pub fn ip_throttle_metrics(
        &self,
        cutoff: i64,
        limit: u32,
    ) -> Result<ThrottleCounters, AccountError> {
        Ok(self.conn.query_row(
            "SELECT COUNT(*), COALESCE(SUM(failures), 0),
                    COALESCE(SUM(CASE WHEN failures >= ?1 THEN 1 ELSE 0 END), 0)
               FROM login_throttle_ip WHERE window_start >= ?2",
            params![limit as i64, cutoff],
            |row| {
                Ok(ThrottleCounters {
                    tracked: row.get(0)?,
                    failures: row.get(1)?,
                    blocked: row.get(2)?,
                })
            },
        )?)
    }

    /// Append an audit record.
    pub fn audit(
        &mut self,
        user_id: Option<i64>,
        tenant_id: Option<i64>,
        action: &str,
        detail: &str,
        now: i64,
    ) -> Result<(), AccountError> {
        self.conn.execute(
            "INSERT INTO audit (ts, user_id, tenant_id, action, detail)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![now, user_id, tenant_id, action, detail],
        )?;
        Ok(())
    }

    /// Delete audit records older than `before`.
    pub fn prune_audit(&mut self, before: i64) -> Result<(), AccountError> {
        self.conn
            .execute("DELETE FROM audit WHERE ts < ?1", params![before])?;
        Ok(())
    }

    /// Fetch a previous idempotent response.
    pub fn idempotent(
        &self,
        user_id: i64,
        key: &str,
    ) -> Result<Option<(i64, String)>, AccountError> {
        let row = self
            .conn
            .query_row(
                "SELECT status, body FROM idempotency WHERE user_id = ?1 AND key = ?2",
                params![user_id, key],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        Ok(row)
    }

    /// Remember an idempotent response.
    pub fn remember_idempotent(
        &mut self,
        user_id: i64,
        key: &str,
        now: i64,
        status: i64,
        body: &str,
    ) -> Result<(), AccountError> {
        self.conn.execute(
            "INSERT OR REPLACE INTO idempotency (user_id, key, created_at, status, body)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![user_id, key, now, status, body],
        )?;
        Ok(())
    }

    /// Delete idempotency records older than `before`.
    pub fn prune_idempotency(&mut self, before: i64) -> Result<(), AccountError> {
        self.conn.execute(
            "DELETE FROM idempotency WHERE created_at < ?1",
            params![before],
        )?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "accounts/tests.rs"]
mod tests;
