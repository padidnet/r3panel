//! Root-owned store of DNS-verified hostnames.
//!
//! Verification must not be forgeable by the panel. The panel database records
//! *intent* (host, tenant, token); this store records *proof* and lives in a
//! root-only directory the panel cannot write. The map is rendered from this
//! store, never from the panel's `verify_status` column.

use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::Path;

use rusqlite::{params, Connection, OptionalExtension};

/// A verified hostname entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Tenant that proved ownership.
    pub tenant_id: i64,
    /// Token that matched the DNS record.
    pub token: String,
    /// Last successful validation.
    pub verified_at: i64,
    /// Last validation attempt.
    pub checked_at: Option<i64>,
    /// First failure since the last success, while inside the grace window.
    pub failed_at: Option<i64>,
}

/// Root-only verified-host database.
pub struct Verified {
    conn: Connection,
}

impl Verified {
    /// Open (or create) the store and enforce root-only directory permissions.
    pub fn open(path: &Path) -> Result<Self, String> {
        let parent = path
            .parent()
            .ok_or_else(|| "verified database path has no parent".to_string())?;
        if !parent.exists() {
            fs::create_dir_all(parent).map_err(|error| format!("{}: {error}", parent.display()))?;
            fs::set_permissions(parent, fs::Permissions::from_mode(0o700))
                .map_err(|error| format!("{}: {error}", parent.display()))?;
        }
        // Tests run as the developer user; production runs as root and must
        // never trust a panel-writable directory.
        if !cfg!(test) {
            let metadata = fs::symlink_metadata(parent)
                .map_err(|error| format!("{}: {error}", parent.display()))?;
            if !metadata.file_type().is_dir()
                || metadata.uid() != 0
                || metadata.permissions().mode() & 0o077 != 0
            {
                return Err(format!(
                    "{} must be root-owned with mode 0700",
                    parent.display()
                ));
            }
        }
        if let Ok(metadata) = fs::symlink_metadata(path) {
            if !metadata.file_type().is_file() {
                return Err(format!("{} must be a regular file", path.display()));
            }
        }
        let conn =
            Connection::open(path).map_err(|error| format!("{}: {error}", path.display()))?;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))
            .map_err(|error| format!("{}: {error}", path.display()))?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             CREATE TABLE IF NOT EXISTS verified (
                 host        TEXT PRIMARY KEY,
                 tenant_id   INTEGER NOT NULL,
                 token       TEXT NOT NULL,
                 verified_at INTEGER NOT NULL,
                 checked_at  INTEGER,
                 failed_at   INTEGER
             ) STRICT;",
        )
        .map_err(|error| format!("{}: {error}", path.display()))?;
        for column in ["checked_at", "failed_at"] {
            let sql = format!("ALTER TABLE verified ADD COLUMN {column} INTEGER");
            match conn.execute(&sql, []) {
                Ok(_) => {}
                Err(error) if error.to_string().contains("duplicate column name") => {}
                Err(error) => return Err(format!("{}: {error}", path.display())),
            }
        }
        Ok(Self { conn })
    }

    /// Look up one host.
    pub fn get(&self, host: &str) -> Result<Option<Entry>, String> {
        self.conn
            .query_row(
                "SELECT tenant_id, token, verified_at, checked_at, failed_at
                   FROM verified WHERE host = ?1",
                params![host],
                |row| {
                    Ok(Entry {
                        tenant_id: row.get(0)?,
                        token: row.get(1)?,
                        verified_at: row.get(2)?,
                        checked_at: row.get(3)?,
                        failed_at: row.get(4)?,
                    })
                },
            )
            .optional()
            .map_err(|error| error.to_string())
    }

    /// Record or refresh a successful proof.
    pub fn upsert_success(
        &mut self,
        host: &str,
        tenant_id: i64,
        token: &str,
        now: i64,
    ) -> Result<(), String> {
        self.conn
            .execute(
                "INSERT INTO verified (host, tenant_id, token, verified_at, checked_at, failed_at)
                 VALUES (?1, ?2, ?3, ?4, ?4, NULL)
                 ON CONFLICT(host) DO UPDATE SET
                     tenant_id = excluded.tenant_id,
                     token = excluded.token,
                     verified_at = excluded.verified_at,
                     checked_at = excluded.checked_at,
                     failed_at = NULL",
                params![host, tenant_id, token, now],
            )
            .map_err(|error| error.to_string())?;
        Ok(())
    }

    /// Record a failed attempt, starting the grace window if this is the first.
    pub fn mark_failure(&mut self, host: &str, now: i64) -> Result<i64, String> {
        self.conn
            .execute(
                "UPDATE verified
                    SET checked_at = ?2, failed_at = COALESCE(failed_at, ?2)
                  WHERE host = ?1",
                params![host, now],
            )
            .map_err(|error| error.to_string())?;
        let failed: Option<i64> = self
            .conn
            .query_row(
                "SELECT failed_at FROM verified WHERE host = ?1",
                params![host],
                |row| row.get(0),
            )
            .optional()
            .map_err(|error| error.to_string())?
            .flatten();
        Ok(failed.unwrap_or(now))
    }

    /// Remove one host.
    pub fn remove(&mut self, host: &str) -> Result<(), String> {
        self.conn
            .execute("DELETE FROM verified WHERE host = ?1", params![host])
            .map_err(|error| error.to_string())?;
        Ok(())
    }

    /// Drop entries whose host is no longer claimed in the panel database.
    pub fn retain(&mut self, hosts: &[String]) -> Result<(), String> {
        let mut stale = Vec::new();
        {
            let mut statement = self
                .conn
                .prepare("SELECT host FROM verified")
                .map_err(|error| error.to_string())?;
            let rows = statement
                .query_map([], |row| row.get::<_, String>(0))
                .map_err(|error| error.to_string())?;
            for row in rows {
                let host = row.map_err(|error| error.to_string())?;
                if !hosts.contains(&host) {
                    stale.push(host);
                }
            }
        }
        for host in stale {
            self.remove(&host)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("r3panel-verified-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir.join("verified.db")
    }

    #[test]
    fn store_rejects_symlink_database() {
        let path = temp("symlink");
        let parent = path.parent().unwrap();
        fs::create_dir_all(parent).unwrap();
        let real = parent.join("real.db");
        fs::write(&real, b"").unwrap();
        std::os::unix::fs::symlink(&real, &path).unwrap();
        assert!(Verified::open(&path).is_err());
    }

    #[test]
    fn store_upsert_retain_remove() {
        let path = temp("store");
        let mut store = Verified::open(&path).unwrap();
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let token = "a".repeat(64);
        store
            .upsert_success("shop.example.com", 30_000, &token, 10)
            .unwrap();
        let entry = store.get("shop.example.com").unwrap().unwrap();
        assert_eq!(entry.tenant_id, 30_000);
        assert_eq!(entry.token, token);
        assert_eq!(entry.verified_at, 10);
        assert_eq!(entry.checked_at, Some(10));
        assert_eq!(entry.failed_at, None);
        store.retain(&["shop.example.com".to_string()]).unwrap();
        assert!(store.get("shop.example.com").unwrap().is_some());
        store.retain(&[]).unwrap();
        assert!(store.get("shop.example.com").unwrap().is_none());
        store.remove("shop.example.com").unwrap();
    }
}
