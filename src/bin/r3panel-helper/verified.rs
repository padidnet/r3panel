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
            let metadata =
                fs::metadata(parent).map_err(|error| format!("{}: {error}", parent.display()))?;
            if metadata.uid() != 0 || metadata.permissions().mode() & 0o077 != 0 {
                return Err(format!(
                    "{} must be root-owned with mode 0700",
                    parent.display()
                ));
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
                 verified_at INTEGER NOT NULL
             ) STRICT;",
        )
        .map_err(|error| format!("{}: {error}", path.display()))?;
        Ok(Self { conn })
    }

    /// Look up one host.
    pub fn get(&self, host: &str) -> Result<Option<Entry>, String> {
        self.conn
            .query_row(
                "SELECT tenant_id, token FROM verified WHERE host = ?1",
                params![host],
                |row| {
                    Ok(Entry {
                        tenant_id: row.get(0)?,
                        token: row.get(1)?,
                    })
                },
            )
            .optional()
            .map_err(|error| error.to_string())
    }

    /// Record or refresh a proof.
    pub fn upsert(
        &mut self,
        host: &str,
        tenant_id: i64,
        token: &str,
        now: i64,
    ) -> Result<(), String> {
        self.conn
            .execute(
                "INSERT INTO verified (host, tenant_id, token, verified_at)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(host) DO UPDATE SET
                     tenant_id = excluded.tenant_id,
                     token = excluded.token,
                     verified_at = excluded.verified_at",
                params![host, tenant_id, token, now],
            )
            .map_err(|error| error.to_string())?;
        Ok(())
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
    fn store_upsert_retain_remove() {
        let path = temp("store");
        let mut store = Verified::open(&path).unwrap();
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let token = "a".repeat(64);
        store
            .upsert("shop.example.com", 30_000, &token, 10)
            .unwrap();
        assert_eq!(
            store.get("shop.example.com").unwrap(),
            Some(Entry {
                tenant_id: 30_000,
                token: token.clone()
            })
        );
        store.retain(&["shop.example.com".to_string()]).unwrap();
        assert!(store.get("shop.example.com").unwrap().is_some());
        store.retain(&[]).unwrap();
        assert!(store.get("shop.example.com").unwrap().is_none());
        store.remove("shop.example.com").unwrap();
    }
}
