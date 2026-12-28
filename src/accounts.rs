//! Panel users, sessions, audit and idempotency.
//!
//! All SQL for the authentication state lives here; password verification and
//! token generation live in [`crate::auth`]. The panel user is not a tenant and
//! never receives a tenant uid.

use std::fmt;

use rusqlite::{params, OptionalExtension};

use crate::store::Store;

pub use crate::store::User;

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
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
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

impl Store {
    /// Look up a user and password hash by login name.
    pub fn user_by_name(&self, username: &str) -> Result<Option<(User, String)>, AccountError> {
        let row = self
            .conn
            .query_row(
                "SELECT id, username, display_name, email, role, disabled, root, php,
                        state, quota_mb, quota_inodes, deleted_at, created_at,
                        package_id, suspended_at, suspended_reason, password_hash
                   FROM users WHERE username = ?1",
                params![username],
                |row| Ok((crate::store::row_to_user(row)?, row.get(16)?)),
            )
            .optional()?;
        Ok(row)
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
                 (token_hash, user_id, csrf, created_at, expires_at, absolute_expires_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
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
                "SELECT u.id, u.username, u.display_name, u.email, u.role, u.disabled,
                        u.root, u.php, u.state, u.quota_mb, u.quota_inodes,
                        u.deleted_at, u.created_at, u.package_id, u.suspended_at,
                        u.suspended_reason, s.csrf, s.expires_at, s.absolute_expires_at
                   FROM sessions s JOIN users u ON u.id = s.user_id
                  WHERE s.token_hash = ?1",
                params![token_hash],
                |row| {
                    Ok(Session {
                        user: crate::store::row_to_user(row)?,
                        csrf: row.get(16)?,
                        expires_at: row.get(17)?,
                        absolute_expires_at: row.get(18)?,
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
        expires_at: i64,
    ) -> Result<(), AccountError> {
        self.conn.execute(
            "UPDATE sessions SET expires_at = ?2 WHERE token_hash = ?1",
            params![token_hash, expires_at],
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

    /// Delete every session belonging to one user.
    pub fn delete_user_sessions(&mut self, user_id: i64) -> Result<usize, AccountError> {
        Ok(self
            .conn
            .execute("DELETE FROM sessions WHERE user_id = ?1", params![user_id])?)
    }

    /// Delete a user's sessions except one preserved token hash.
    pub fn delete_other_sessions(
        &mut self,
        user_id: i64,
        keep: &[u8],
    ) -> Result<usize, AccountError> {
        Ok(self.conn.execute(
            "DELETE FROM sessions WHERE user_id = ?1 AND token_hash <> ?2",
            params![user_id, keep],
        )?)
    }

    /// Delete expired sessions.
    pub fn prune_sessions(&mut self, now: i64) -> Result<(), AccountError> {
        self.conn.execute(
            "DELETE FROM sessions WHERE expires_at <= ?1 OR absolute_expires_at <= ?1",
            params![now],
        )?;
        Ok(())
    }

    fn throttle_blocked(
        &self,
        scope: &str,
        subject: &str,
        now: i64,
        window: i64,
        limit: u32,
    ) -> Result<bool, AccountError> {
        let row: Option<(i64, i64)> = self
            .conn
            .query_row(
                "SELECT failures, window_start FROM login_throttle
                  WHERE scope = ?1 AND subject = ?2",
                params![scope, subject],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        Ok(match row {
            Some((failures, start)) if now - start <= window => failures >= limit as i64,
            _ => false,
        })
    }

    fn throttle_failed(
        &mut self,
        scope: &str,
        subject: &str,
        now: i64,
        window: i64,
    ) -> Result<(), AccountError> {
        self.conn.execute(
            "DELETE FROM login_throttle WHERE window_start < ?1",
            params![now - window],
        )?;
        self.conn.execute(
            "INSERT INTO login_throttle (scope, subject, failures, window_start)
             VALUES (?1, ?2, 1, ?3)
             ON CONFLICT(scope, subject) DO UPDATE SET
                 failures = CASE WHEN ?3 - window_start > ?4 THEN 1 ELSE failures + 1 END,
                 window_start = CASE WHEN ?3 - window_start > ?4 THEN ?3 ELSE window_start END",
            params![scope, subject, now, window],
        )?;
        Ok(())
    }

    fn throttle_metrics_for(
        &self,
        scope: &str,
        cutoff: i64,
        limit: u32,
    ) -> Result<ThrottleCounters, AccountError> {
        Ok(self.conn.query_row(
            "SELECT COUNT(*), COALESCE(SUM(failures), 0),
                    COALESCE(SUM(CASE WHEN failures >= ?1 THEN 1 ELSE 0 END), 0)
               FROM login_throttle WHERE scope = ?2 AND window_start >= ?3",
            params![limit as i64, scope, cutoff],
            |row| {
                Ok(ThrottleCounters {
                    tracked: row.get(0)?,
                    failures: row.get(1)?,
                    blocked: row.get(2)?,
                })
            },
        )?)
    }

    /// Is this login name inside an active failure window?
    pub fn login_blocked(
        &self,
        username: &str,
        now: i64,
        window: i64,
        limit: u32,
    ) -> Result<bool, AccountError> {
        self.throttle_blocked("username", username, now, window, limit)
    }

    /// Count a failed login, resetting an expired window.
    pub fn login_failed(
        &mut self,
        username: &str,
        now: i64,
        window: i64,
    ) -> Result<(), AccountError> {
        self.throttle_failed("username", username, now, window)
    }

    /// Clear a login name's failures after a successful login.
    pub fn login_succeeded(&mut self, username: &str) -> Result<(), AccountError> {
        self.conn.execute(
            "DELETE FROM login_throttle WHERE scope = 'username' AND subject = ?1",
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

    /// Is this source address inside an active failure window?
    pub fn login_ip_blocked(
        &self,
        ip: &str,
        now: i64,
        window: i64,
        limit: u32,
    ) -> Result<bool, AccountError> {
        self.throttle_blocked("ip", ip, now, window, limit)
    }

    /// Count a failed login from a source address, resetting an expired window.
    pub fn login_ip_failed(&mut self, ip: &str, now: i64, window: i64) -> Result<(), AccountError> {
        self.throttle_failed("ip", ip, now, window)
    }

    /// Aggregate counters for active username throttle rows.
    pub fn user_throttle_metrics(
        &self,
        cutoff: i64,
        limit: u32,
    ) -> Result<ThrottleCounters, AccountError> {
        self.throttle_metrics_for("username", cutoff, limit)
    }

    /// Aggregate counters for active source-address throttle rows.
    pub fn ip_throttle_metrics(
        &self,
        cutoff: i64,
        limit: u32,
    ) -> Result<ThrottleCounters, AccountError> {
        self.throttle_metrics_for("ip", cutoff, limit)
    }

    /// Append an audit record.
    pub fn audit(
        &mut self,
        user_id: Option<i64>,
        target_user_id: Option<i64>,
        action: &str,
        detail: &str,
        now: i64,
    ) -> Result<(), AccountError> {
        self.conn.execute(
            "INSERT INTO audit (ts, user_id, target_user_id, action, detail)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![now, user_id, target_user_id, action, detail],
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
