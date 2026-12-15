//! JSON shapes shared by the CLI and the HTTP API.

use serde_json::{json, Value};

use crate::{domains, names, store};

/// One hosting user.
pub fn user(user: &store::User) -> Value {
    json!({
        "id": user.id,
        "username": user.username,
        "display_name": user.display_name,
        "role": user.role,
        "disabled": user.disabled,
        "state": user.state,
        "root": user.root,
        "php": user.php,
        "quota_mb": user.quota_mb,
        "quota_inodes": user.quota_inodes,
        "unix_user": names::unix_user(&user.username),
        "database_user": names::database_user(&user.username),
        "crontab": names::unix_user(&user.username),
    })
}

/// One hostname binding.
pub fn domain(domain: &store::Domain) -> Value {
    json!({
        "host": domain.host,
        "user_id": domain.user_id,
        "web_path": domain.web_path,
        "php": domain.php,
        "status": domain.status,
        "verify_token": domain.token,
        "txt_name": domains::verification_name(&domain.host),
        "txt_value": format!("r3panel-verify={}", domain.token),
        "verified_at": domain.verified_at,
        "checked_at": domain.checked_at,
        "failed_at": domain.failed_at,
    })
}

/// One user-owned database.
pub fn user_database(database: &store::UserDatabase) -> Value {
    json!({
        "id": database.id,
        "user_id": database.user_id,
        "name": database.name,
        "state": database.state,
        "created_at": database.created_at,
        "password_user": database.password_user,
        "password_version": database.password_version,
        "password_rotated_at": database.password_rotated_at,
    })
}

/// Revealed per-database password credentials.
pub fn database_credentials(credentials: &crate::databases::DatabaseCredentials) -> Value {
    json!({
        "username": credentials.username,
        "password": credentials.password,
        "version": credentials.version,
        "rotated_at": credentials.rotated_at,
    })
}

/// One recorded database backup metadata row.
pub fn database_backup(backup: &store::DatabaseBackup) -> Value {
    json!({
        "id": backup.id,
        "database_id": backup.database_id,
        "user_id": backup.user_id,
        "label": backup.label,
        "size_bytes": backup.size_bytes,
        "checksum_sha256": backup.checksum_sha256,
        "status": backup.status,
        "created_at": backup.created_at,
        "completed_at": backup.completed_at,
    })
}

/// One admin-only rename maintenance job.
pub fn rename_job(job: &store::RenameJob) -> Value {
    json!({
        "id": job.id,
        "user_id": job.user_id,
        "old_username": job.old_username,
        "new_username": job.new_username,
        "status": job.status,
        "stage": job.stage,
        "backup_dir": job.backup_dir,
        "error": job.error,
        "created_at": job.created_at,
        "updated_at": job.updated_at,
        "completed_at": job.completed_at,
    })
}

/// One user SSH public key.
pub fn user_key(key: &store::UserKey) -> Value {
    json!({
        "id": key.id,
        "user_id": key.user_id,
        "name": key.name,
        "public_key": key.public_key,
        "fingerprint": key.fingerprint,
        "created_at": key.created_at,
    })
}

/// One user cron job.
pub fn cron_job(job: &store::CronJob) -> Value {
    json!({
        "id": job.id,
        "user_id": job.user_id,
        "schedule": job.schedule,
        "command": job.command,
        "enabled": job.enabled,
        "timeout_seconds": job.timeout_seconds,
        "memory_mb": job.memory_mb,
        "log_file": format!("logs/cron/{}.log", job.id),
        "created_at": job.created_at,
        "updated_at": job.updated_at,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_user() -> store::User {
        store::User {
            id: 30_000,
            username: "shop".to_string(),
            display_name: "Shop".to_string(),
            role: "user".to_string(),
            disabled: false,
            root: "/home/shop".to_string(),
            php: "8.2".to_string(),
            state: "running".to_string(),
            quota_mb: 2048,
            quota_inodes: 0,
            deleted_at: None,
            created_at: 1,
        }
    }

    #[test]
    fn user_shape_has_paths_and_derived_names() {
        let value = user(&sample_user());
        assert_eq!(value["id"], json!(30_000));
        assert_eq!(value["unix_user"], json!("shop"));
        assert_eq!(value["database_user"], json!("shop"));
        assert_eq!(value["root"], json!("/home/shop"));
        assert_eq!(value["state"], json!("running"));
    }

    #[test]
    fn domain_shape_has_web_path_and_verification_fields() {
        let value = domain(&store::Domain {
            host: "shop.example.com".to_string(),
            user_id: 30_000,
            web_path: "sites/shop".to_string(),
            php: "8.2".to_string(),
            token: "a".repeat(64),
            status: "failing".to_string(),
            verified_at: Some(10),
            checked_at: Some(20),
            failed_at: Some(20),
        });
        assert_eq!(value["web_path"], json!("sites/shop"));
        assert_eq!(value["php"], json!("8.2"));
        assert_eq!(value["user_id"], json!(30_000));
        assert_eq!(value["txt_name"], json!("_r3panel.shop.example.com"));
        assert_eq!(value["failed_at"], json!(20));
    }

    #[test]
    fn key_database_and_cron_shapes_have_no_secret_material() {
        let key = user_key(&store::UserKey {
            id: 7,
            user_id: 30_000,
            name: "laptop".to_string(),
            public_key: "ssh-ed25519 AAAA".to_string(),
            fingerprint: "SHA256:abc".to_string(),
            created_at: 12,
        });
        assert_eq!(key["fingerprint"], json!("SHA256:abc"));
        let database = user_database(&store::UserDatabase {
            id: 3,
            user_id: 30_000,
            name: "shop_shopdb".to_string(),
            state: "active".to_string(),
            created_at: 12,
            password_user: true,
            password_version: 2,
            password_rotated_at: Some(20),
        });
        assert_eq!(database["name"], json!("shop_shopdb"));
        assert_eq!(database["password_user"], json!(true));
        assert_eq!(database["password_version"], json!(2));
        let backup = database_backup(&store::DatabaseBackup {
            id: 9,
            database_id: 3,
            user_id: 30_000,
            label: "nightly".to_string(),
            size_bytes: 4096,
            checksum_sha256: "a".repeat(64),
            status: "verified".to_string(),
            created_at: 30,
            completed_at: Some(31),
        });
        assert_eq!(backup["label"], json!("nightly"));
        assert_eq!(backup["size_bytes"], json!(4096));
        let job = cron_job(&store::CronJob {
            id: 5,
            user_id: 30_000,
            schedule: "*/5 * * * *".to_string(),
            command: "php cron.php".to_string(),
            enabled: true,
            timeout_seconds: 3600,
            memory_mb: 512,
            created_at: 1,
            updated_at: 2,
        });
        assert_eq!(job["schedule"], json!("*/5 * * * *"));
        assert_eq!(job["enabled"], json!(true));
        assert_eq!(job["timeout_seconds"], json!(3600));
        assert_eq!(job["memory_mb"], json!(512));
        assert_eq!(job["log_file"], json!("logs/cron/5.log"));
    }
}
