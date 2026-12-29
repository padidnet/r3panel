//! JSON shapes shared by the CLI and the HTTP API.

use serde_json::{json, Value};

use crate::{domains, names, store};

/// One hosting user.
pub fn user(user: &store::User) -> Value {
    json!({
        "id": user.id,
        "username": user.username,
        "display_name": user.display_name,
        "email": user.email,
        "role": user.role,
        "disabled": user.disabled,
        "state": user.state,
        "suspended_at": user.suspended_at,
        "suspended_reason": user.suspended_reason,
        "root": user.root,
        "php": user.php,
        "quota_mb": user.quota_mb,
        "quota_inodes": user.quota_inodes,
        "package_id": user.package_id,
        "unix_user": names::unix_user(&user.username),
        "database_user": names::database_user(&user.username),
        "crontab": names::unix_user(&user.username),
    })
}

/// One hosting package definition.
pub fn package(package: &crate::packages::Package) -> Value {
    json!({
        "id": package.id,
        "name": package.name,
        "quota_mb": package.quota_mb,
        "quota_inodes": package.quota_inodes,
        "bandwidth_mb": package.bandwidth_mb,
        "cpu_quota_percent": package.cpu_quota_percent,
        "memory_limit_mb": package.memory_limit_mb,
        "io_weight": package.io_weight,
        "max_processes": package.max_processes,
        "bandwidth_rate_kbps": package.bandwidth_rate_kbps,
        "max_domains": package.max_domains,
        "max_databases": package.max_databases,
        "max_ssh_keys": package.max_ssh_keys,
        "max_cron_jobs": package.max_cron_jobs,
        "sftp_enabled": package.sftp_enabled,
        "webdav_enabled": package.webdav_enabled,
        "ssh_shell_enabled": package.ssh_shell_enabled,
        "php_enabled": package.php_enabled,
        "php_mode": package.php_mode,
        "max_apps": package.max_apps,
        "cron_enabled": package.cron_enabled,
        "default_php": package.default_php,
        "created_at": package.created_at,
        "updated_at": package.updated_at,
    })
}

/// One user's package assignment, overrides and effective limits.
pub fn user_limits(view: &crate::control::UserLimitView) -> Value {
    let overrides = &view.overrides;
    json!({
        "package_id": view.package.as_ref().map(|package| package.id),
        "package": view.package.as_ref().map(|package| package.name.clone()),
        "overrides": {
            "quota_mb": overrides.quota_mb,
            "quota_inodes": overrides.quota_inodes,
            "bandwidth_mb": overrides.bandwidth_mb,
            "cpu_quota_percent": overrides.cpu_quota_percent,
            "memory_limit_mb": overrides.memory_limit_mb,
            "io_weight": overrides.io_weight,
            "max_processes": overrides.max_processes,
            "bandwidth_rate_kbps": overrides.bandwidth_rate_kbps,
            "max_domains": overrides.max_domains,
            "max_databases": overrides.max_databases,
            "max_ssh_keys": overrides.max_ssh_keys,
            "max_cron_jobs": overrides.max_cron_jobs,
            "php": overrides.php,
            "sftp_enabled": overrides.sftp_enabled,
            "webdav_enabled": overrides.webdav_enabled,
            "ssh_shell_enabled": overrides.ssh_shell_enabled,
            "php_enabled": overrides.php_enabled,
            "php_mode": overrides.php_mode,
            "max_apps": overrides.max_apps,
            "cron_enabled": overrides.cron_enabled,
        },
        "effective": {
            "quota_mb": view.effective.quota_mb,
            "quota_inodes": view.effective.quota_inodes,
            "bandwidth_mb": view.effective.bandwidth_mb,
            "cpu_quota_percent": view.effective.cpu_quota_percent,
            "memory_limit_mb": view.effective.memory_limit_mb,
            "io_weight": view.effective.io_weight,
            "max_processes": view.effective.max_processes,
            "bandwidth_rate_kbps": view.effective.bandwidth_rate_kbps,
            "max_domains": view.effective.max_domains,
            "max_databases": view.effective.max_databases,
            "max_ssh_keys": view.effective.max_ssh_keys,
            "max_cron_jobs": view.effective.max_cron_jobs,
            "php": view.effective.php,
            "sftp_enabled": view.effective.sftp_enabled,
            "webdav_enabled": view.effective.webdav_enabled,
            "ssh_shell_enabled": view.effective.ssh_shell_enabled,
            "php_enabled": view.effective.php_enabled,
            "php_mode": view.effective.php_mode,
            "max_apps": view.effective.max_apps,
            "cron_enabled": view.effective.cron_enabled,
        },
    })
}

/// Aggregate panel status.
pub fn status(status: &crate::system::Status) -> Value {
    json!({
        "version": status.version,
        "schema_version": status.schema_version,
        "state_dir": status.state_dir,
        "user_root": status.user_root,
        "run_dir": status.run_dir,
        "users_total": status.users_total,
        "users_running": status.users_running,
        "users_stopped": status.users_stopped,
        "users_suspended": status.users_suspended,
        "users_error": status.users_error,
        "users_disabled": status.users_disabled,
        "users_root": status.users_root,
        "packages": status.packages,
        "domains_total": status.domains_total,
        "domains_verified": status.domains_verified,
        "domains_pending": status.domains_pending,
        "domains_failing": status.domains_failing,
        "databases_active": status.databases_active,
        "databases_deleting": status.databases_deleting,
        "database_backups": status.database_backups,
        "ssh_keys": status.ssh_keys,
        "cron_jobs": status.cron_jobs,
        "queue_pending": status.queue_pending,
        "active_rename_jobs": status.active_rename_jobs,
        "secrets_key_ready": status.secrets_key_ready,
        "bandwidth_period": status.bandwidth_period,
        "bandwidth_used_bytes": status.bandwidth_used_bytes,
        "bandwidth_limited_users": status.bandwidth_limited_users,
    })
}

/// One user's current-month bandwidth usage and limit.
pub fn bandwidth(view: &crate::system::UserBandwidthView) -> Value {
    json!({
        "period": view.period,
        "used_bytes": view.used_bytes,
        "limit_mb": view.limit_mb,
        "limit_bytes": view.limit_bytes,
        "unlimited": view.unlimited,
        "percent": view.percent,
        "limited": view.limited,
        "warned": view.warned,
    })
}

/// One scoped API token (metadata only; never includes the secret/hash).
pub fn api_token(token: &store::ApiToken) -> Value {
    json!({
        "id": token.id,
        "user_id": token.user_id,
        "name": token.name,
        "scopes": token.scopes,
        "created_at": token.created_at,
        "expires_at": token.expires_at,
        "last_used_at": token.last_used_at,
    })
}

/// Newly created API token metadata plus the one-time plaintext secret.
pub fn api_token_created(created: &crate::control::CreatedApiToken) -> Value {
    let mut value = api_token(&created.record);
    value["token"] = json!(created.token);
    value
}

/// Combined throttle and operational metrics for the JSON metrics endpoint.
pub fn metrics(
    throttle: &crate::system::ThrottleSnapshot,
    operational: &crate::system::OperationalMetrics,
    api: &crate::metrics::ApiMetrics,
) -> Value {
    json!({
        "api": {
            "requests_total": api.requests_total(),
            "failures_total": api.failures_total(),
            "series": api.rows().len(),
        },
        "capacity": {
            "usage_snapshots": operational.usage_snapshots,
            "disk_bytes": operational.disk_bytes,
            "database_bytes": operational.database_bytes,
            "database_restricted_users": operational.database_restricted_users,
            "apps_total": operational.apps_total,
            "apps_enabled": operational.apps_enabled,
            "app_deployments_active": operational.app_deployments_active,
            "account_backups_active": operational.account_backups_active,
        },
        "window_seconds": throttle.window,
        "username": throttle_counters(throttle.users, throttle.users_limit),
        "ip": throttle_counters(throttle.ips, throttle.ips_limit),
        "users": {
            "total": operational.users_total,
            "by_state": operational.users_by_state,
            "disabled": operational.users_disabled,
            "root": operational.users_root,
        },
        "domains": {
            "total": operational.domains_total,
            "by_status": operational.domains_by_status,
        },
        "helper": {
            "queue_pending": operational.queue_pending,
            "active_rename_jobs": operational.active_rename_jobs,
            "runs_total": operational.helper.total_runs,
            "failures_total": operational.helper.total_failures,
            "consecutive_failures": operational.helper.consecutive_failures,
            "last_started_at": operational.helper.last_started_at,
            "last_finished_at": operational.helper.last_finished_at,
            "last_success_at": operational.helper.last_success_at,
            "last_error": operational.helper.last_error,
        },
        "bandwidth": {
            "period": operational.bandwidth_period,
            "used_bytes": operational.bandwidth_used_bytes,
            "limited_users": operational.bandwidth_limited_users,
        },
    })
}

/// One audit record.
pub fn audit_entry(entry: &store::AuditEntry) -> Value {
    json!({
        "id": entry.id,
        "ts": entry.ts,
        "user_id": entry.user_id,
        "target_user_id": entry.target_user_id,
        "action": entry.action,
        "detail": entry.detail,
    })
}

/// Pending queue work and active rename maintenance jobs.
pub fn jobs(jobs: &crate::system::Jobs) -> Value {
    json!({
        "queue_pending": jobs.queue_pending,
        "active_rename_jobs": jobs
            .active_rename_jobs
            .iter()
            .map(rename_job)
            .collect::<Vec<_>>(),
    })
}

fn throttle_counters(value: crate::accounts::ThrottleCounters, limit: u32) -> Value {
    json!({
        "limit": limit,
        "tracked": value.tracked,
        "blocked": value.blocked,
        "failures": value.failures,
    })
}

/// Aggregate login throttle counters for the active window.
pub fn throttle_metrics(snapshot: &crate::system::ThrottleSnapshot) -> Value {
    json!({
        "window_seconds": snapshot.window,
        "username": throttle_counters(snapshot.users, snapshot.users_limit),
        "ip": throttle_counters(snapshot.ips, snapshot.ips_limit),
    })
}

/// One hostname binding.
pub fn domain(domain: &store::Domain) -> Value {
    json!({
        "host": domain.host,
        "user_id": domain.user_id,
        "target_kind": domain.target_kind,
        "web_path": domain.web_path,
        "php": domain.php,
        "php_settings_json": domain.php_settings_json,
        "php_extensions_json": domain.php_extensions_json,
        "spa_fallback": domain.spa_fallback,
        "app_id": domain.app_id,
        "target_port": domain.target_port,
        "status": domain.status,
        "verify_token": domain.token,
        "txt_name": domains::verification_name(&domain.host),
        "txt_value": format!("r3panel-verify={}", domain.token),
        "verified_at": domain.verified_at,
        "checked_at": domain.checked_at,
        "failed_at": domain.failed_at,
        "tls_mode": domain.tls_mode,
        "tls_source": domain.tls_source,
        "tls_status": domain.tls_status,
        "tls_expires_at": domain.tls_expires_at,
        "tls_checked_at": domain.tls_checked_at,
        "tls_error": domain.tls_error,
    })
}

/// Per-user resource usage view.
pub fn user_usage(view: &crate::system::UserUsageView) -> Value {
    json!({
        "user_id": view.user_id,
        "disk_bytes": view.disk_bytes,
        "database_bytes": view.database_bytes,
        "total_bytes": view.total_bytes,
        "quota_mb": view.quota_mb,
        "quota_bytes": view.quota_bytes,
        "percent": view.percent,
        "over_quota": view.over_quota,
        "database_over_quota": view.database_over_quota,
        "cpu_usage_usec": view.cpu_usage_usec,
        "memory_bytes": view.memory_bytes,
        "tasks": view.tasks,
        "io_read_bytes": view.io_read_bytes,
        "io_write_bytes": view.io_write_bytes,
        "app_log_bytes": view.app_log_bytes,
        "cron_log_bytes": view.cron_log_bytes,
        "updated_at": view.updated_at,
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

/// One full-account backup/restore job.
pub fn account_backup(job: &store::AccountBackup) -> Value {
    json!({
        "id": job.id,
        "user_id": job.user_id,
        "operation": job.operation,
        "status": job.status,
        "archive_path": job.archive_path,
        "offsite_path": job.offsite_path,
        "size_bytes": job.size_bytes,
        "checksum_sha256": job.checksum_sha256,
        "stage": job.stage,
        "progress": job.progress,
        "error": job.error,
        "created_at": job.created_at,
        "started_at": job.started_at,
        "finished_at": job.finished_at,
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

/// One control-plane update job.
pub fn update_job(job: &store::UpdateJob) -> Value {
    let percent = if job.status == "completed" && job.percent == 0 {
        100
    } else {
        job.percent
    };
    json!({
        "id": job.id,
        "target_version": job.target_version,
        "status": job.status,
        "stage": job.stage,
        "percent": percent,
        "backup_dir": job.backup_dir,
        "error": job.error,
        "requested_at": job.requested_at,
        "started_at": job.started_at,
        "finished_at": job.finished_at,
    })
}

/// Latest-version check state for the root dashboard.
pub fn update_check(check: &store::UpdateCheck) -> Value {
    let latest_version = if check.latest_version.is_empty() {
        Value::Null
    } else {
        Value::String(check.latest_version.clone())
    };
    json!({
        "status": check.status,
        "latest_version": latest_version,
        "error": check.error,
        "requested_at": check.requested_at,
        "started_at": check.started_at,
        "finished_at": check.finished_at,
        "checked_at": check.checked_at,
    })
}

/// One bounded terminal log line for an update job.
pub fn update_log(log: &store::UpdateJobLog) -> Value {
    json!({
        "id": log.id,
        "job_id": log.job_id,
        "ts": log.ts,
        "stage": log.stage,
        "message": log.message,
    })
}

/// Combined current/latest version, check state and latest update job.
pub fn update_status(status: &crate::system::UpdateStatus) -> Value {
    json!({
        "current_version": status.current_version,
        "latest_version": status.latest_version(),
        "update_available": status.update_available(),
        "check": update_check(&status.check),
        "latest_job": status.latest_job.as_ref().map(update_job),
        "logs": status.latest_logs.iter().map(update_log).collect::<Vec<_>>(),
    })
}

/// One long-running app.
pub fn app(app: &store::App) -> Value {
    json!({
        "id": app.id,
        "user_id": app.user_id,
        "name": app.name,
        "runtime": app.runtime,
        "working_dir": app.working_dir,
        "command": app.command,
        "env_json": app.env_json,
        "port": app.port,
        "autostart": app.autostart,
        "enabled": app.enabled,
        "created_at": app.created_at,
        "updated_at": app.updated_at,
    })
}

/// App log tail response.
pub fn app_logs(path: &str, lines: &[String]) -> Value {
    json!({
        "path": path,
        "lines": lines,
        "text": lines.join("\n"),
    })
}

/// Latest helper-measured app worker status.
pub fn app_status(status: &store::AppStatus) -> Value {
    json!({
        "app_id": status.app_id,
        "state": status.state,
        "sub_state": status.sub_state,
        "pid": status.pid,
        "restarts": status.restarts,
        "result": status.result,
        "exit_code": status.exit_code,
        "memory_bytes": status.memory_bytes,
        "tasks": status.tasks,
        "last_error": status.last_error,
        "updated_at": status.updated_at,
    })
}

/// One Composer deployment job.
pub fn app_deployment(job: &store::AppDeployment) -> Value {
    json!({
        "id": job.id,
        "app_id": job.app_id,
        "user_id": job.user_id,
        "status": job.status,
        "stage": job.stage,
        "error": job.error,
        "output": job.output,
        "requested_at": job.requested_at,
        "started_at": job.started_at,
        "finished_at": job.finished_at,
    })
}

/// App worker diagnostics plus log tail and latest deployment.
pub fn app_diagnostics(view: &crate::control::AppDiagnosticsView) -> Value {
    json!({
        "app": app(&view.app),
        "healthy": view.healthy,
        "restart_policy": view.restart_policy,
        "restart_sec": view.restart_sec,
        "status": app_status(&view.status),
        "log_path": view.log_path,
        "log_lines": view.log_lines,
        "log_text": view.log_lines.join("\n"),
        "latest_deployment": view.latest_deployment.as_ref().map(app_deployment),
    })
}

/// One notification inbox entry.
pub fn notification(item: &store::Notification) -> Value {
    json!({
        "id": item.id,
        "user_id": item.user_id,
        "category": item.category,
        "severity": item.severity,
        "message": item.message,
        "created_at": item.created_at,
        "read_at": item.read_at,
    })
}

/// TOTP enrollment status.
pub fn totp_status(status: &crate::control::TotpStatus) -> Value {
    json!({
        "enabled": status.enabled,
        "pending": status.pending,
        "recovery_codes_remaining": status.recovery_codes_remaining,
    })
}

/// Pending TOTP enrollment material.
pub fn totp_setup(setup: &crate::control::TotpSetup) -> Value {
    json!({
        "secret": setup.secret,
        "otpauth_uri": setup.otpauth_uri,
    })
}

/// One optional domain sub-path route.
pub fn domain_route(route: &store::DomainPathRoute) -> Value {
    json!({
        "id": route.id,
        "domain_host": route.domain_host,
        "path_prefix": route.path_prefix,
        "target_kind": route.target_kind,
        "app_id": route.app_id,
        "target_port": route.target_port,
        "web_path": route.web_path,
        "created_at": route.created_at,
        "updated_at": route.updated_at,
    })
}

/// One PHP version and its globally enabled extension baseline.
pub fn php_version(info: &crate::php::PhpVersionInfo) -> Value {
    json!({
        "version": info.version,
        "global_extensions": info.global_extensions,
        "approved_extensions": crate::php::BASELINE_EXTENSIONS,
        "modes": crate::php::PHP_MODES,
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
            email: String::new(),
            role: "user".to_string(),
            disabled: false,
            root: "/home/shop".to_string(),
            php: "8.2".to_string(),
            state: "running".to_string(),
            quota_mb: 2048,
            quota_inodes: 0,
            deleted_at: None,
            suspended_at: None,
            suspended_reason: String::new(),
            created_at: 1,
            package_id: None,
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
            target_kind: "php".to_string(),
            web_path: "sites/shop".to_string(),
            php: "8.2".to_string(),
            php_settings_json: "{}".to_string(),
            php_extensions_json: "[]".to_string(),
            spa_fallback: false,
            app_id: None,
            target_port: None,
            token: "a".repeat(64),
            status: "failing".to_string(),
            verified_at: Some(10),
            checked_at: Some(20),
            failed_at: Some(20),
            tls_mode: "on".to_string(),
            tls_source: "acme".to_string(),
            tls_status: "active".to_string(),
            tls_expires_at: Some(30),
            tls_checked_at: Some(25),
            tls_error: String::new(),
        });
        assert_eq!(value["web_path"], json!("sites/shop"));
        assert_eq!(value["php"], json!("8.2"));
        assert_eq!(value["user_id"], json!(30_000));
        assert_eq!(value["txt_name"], json!("_r3panel.shop.example.com"));
        assert_eq!(value["failed_at"], json!(20));
        assert_eq!(value["tls_mode"], json!("on"));
        assert_eq!(value["tls_status"], json!("active"));
        assert_eq!(value["tls_expires_at"], json!(30));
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
