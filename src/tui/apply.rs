//! Execute TUI effects through the shared in-process control layer.

use crate::{auth, config, control, packages, store, system};

use super::model::{load_with_limit, Effect, Message, TuiState};

/// Apply one effect and reload state, setting a success/error message.
pub fn apply_effect(
    store: &mut store::Store,
    config: &config::Config,
    state: &mut TuiState,
    effect: Effect,
) {
    match &effect {
        Effect::Refresh => {
            match reload(store, config, state) {
                Ok(()) => state.set_message(Message::info("refreshed")),
                Err(error) => state.set_message(Message::error(error)),
            }
            return;
        }
        Effect::SetAuditLimit { limit } => {
            state.audit_limit = *limit;
            match reload(store, config, state) {
                Ok(()) => state.set_message(Message::info(format!("audit limit set to {limit}"))),
                Err(error) => state.set_message(Message::error(error)),
            }
            return;
        }
        _ => {}
    }
    let result = execute(store, config, &effect);
    match result {
        Ok(message) => match reload(store, config, state) {
            Ok(()) => state.set_message(Message::info(message)),
            Err(error) => state.set_message(Message::error(error)),
        },
        Err(error) => state.set_message(Message::error(error)),
    }
}

fn reload(
    store: &store::Store,
    config: &config::Config,
    state: &mut TuiState,
) -> Result<(), String> {
    let data =
        load_with_limit(store, config, state.audit_limit).map_err(|error| error.to_string())?;
    state.set_data(data);
    Ok(())
}

fn ctrl<T>(result: Result<T, control::ControlError>) -> Result<T, String> {
    result.map_err(|error| error.to_string())
}

fn st<T>(result: Result<T, store::StoreError>) -> Result<T, String> {
    result.map_err(|error| error.to_string())
}

fn now() -> i64 {
    system::now()
}

#[allow(clippy::too_many_lines)]
fn execute(
    store: &mut store::Store,
    config: &config::Config,
    effect: &Effect,
) -> Result<String, String> {
    match effect {
        Effect::Refresh | Effect::SetAuditLimit { .. } => unreachable!(),
        Effect::PhpReload => {
            let outcome = ctrl(control::request_php_reload(
                store,
                config,
                None,
                30_000,
                now(),
            ))?;
            Ok(format!("{} ({})", outcome.message, outcome.status))
        }
        Effect::CheckUpdate => {
            let check = ctrl(control::request_update_check(store, config, None, now()))?;
            Ok(format!(
                "latest-version check {} (latest {})",
                check.status,
                if check.latest_version.is_empty() {
                    "unknown"
                } else {
                    check.latest_version.as_str()
                }
            ))
        }
        Effect::FileOperation {
            user_id,
            kind,
            path,
            mode,
            ..
        } => {
            let outcome = ctrl(control::request_file_operation(
                store,
                config,
                *user_id,
                kind,
                path,
                mode.as_deref(),
                None,
                30_000,
                now(),
            ))?;
            Ok(format!("{} ({})", outcome.message, outcome.status))
        }
        Effect::RequestUpdate { target_version } => {
            let job = ctrl(control::request_update(
                store,
                config,
                target_version,
                None,
                now(),
            ))?;
            Ok(format!(
                "update job {} queued for {}",
                job.id, job.target_version
            ))
        }
        Effect::StartUser { id, username } => {
            ctrl(control::user_action(
                store,
                config,
                *id,
                control::UserAction::Start,
                None,
                now(),
            ))?;
            Ok(format!("start queued for {username}"))
        }
        Effect::StopUser { id, username } => {
            ctrl(control::user_action(
                store,
                config,
                *id,
                control::UserAction::Stop,
                None,
                now(),
            ))?;
            Ok(format!("stop queued for {username}"))
        }
        Effect::SuspendUser {
            user_id,
            username,
            action,
            reason,
        } => {
            if action == "suspend" {
                ctrl(control::suspend_user(
                    store,
                    config,
                    *user_id,
                    reason,
                    None,
                    now(),
                ))?;
                Ok(format!("suspend queued for {username}"))
            } else {
                ctrl(control::resume_user(store, config, *user_id, None, now()))?;
                Ok(format!("resume queued for {username}"))
            }
        }
        Effect::AddUser {
            username,
            display_name,
            email,
            password,
            allow_weak_password,
            role,
            php,
            quota_mb,
            quota_inodes,
            bandwidth_mb,
            max_domains,
            max_databases,
            max_ssh_keys,
            max_cron_jobs,
            package_id,
        } => {
            let default_php = config
                .php_versions
                .first()
                .cloned()
                .ok_or_else(|| "no PHP versions are configured".to_string())?;
            let explicit_php = php.clone();
            let effective_base_php = explicit_php.clone().unwrap_or(default_php);
            let mut overrides = packages::UserOverrides {
                quota_inodes: *quota_inodes,
                bandwidth_mb: *bandwidth_mb,
                max_domains: *max_domains,
                max_databases: *max_databases,
                max_ssh_keys: *max_ssh_keys,
                max_cron_jobs: *max_cron_jobs,
                ..packages::UserOverrides::default()
            };
            if package_id.is_some() {
                if let Some(version) = explicit_php {
                    overrides.php = Some(version);
                }
                if let Some(value) = quota_mb {
                    overrides.quota_mb = Some(*value);
                }
            }
            let base_quota = if package_id.is_some() {
                0
            } else {
                quota_mb.unwrap_or(0)
            };
            let hash = auth::hash_password(password).map_err(|error| error.to_string())?;
            let user = ctrl(control::create_user(
                store,
                config,
                &store::NewUser {
                    username: username.clone(),
                    display_name: display_name.clone(),
                    email: email.clone(),
                    role: role.clone(),
                    php: effective_base_php,
                    quota_mb: base_quota,
                },
                &hash,
                password,
                *allow_weak_password,
                *package_id,
                &overrides,
                None,
                now(),
            ))?;
            Ok(format!("user {} created (id {})", user.username, user.id))
        }
        Effect::SetUserPassword {
            user_id,
            username,
            password,
        } => {
            ctrl(control::set_user_password(
                store,
                config,
                *user_id,
                password,
                None,
                now(),
            ))?;
            Ok(format!("password updated for {username}"))
        }
        Effect::SetUserDisabled {
            user_id, disabled, ..
        } => {
            let user = st(store.user(*user_id))?
                .ok_or_else(|| format!("user {user_id} does not exist"))?;
            let updated = ctrl(control::set_user_disabled(
                store,
                &user.username,
                *disabled,
                None,
                now(),
            ))?;
            Ok(format!(
                "user {} disabled={}",
                updated.username, updated.disabled
            ))
        }
        Effect::SetUserRole { user_id, role, .. } => {
            let user = st(store.user(*user_id))?
                .ok_or_else(|| format!("user {user_id} does not exist"))?;
            let updated = ctrl(control::set_user_role(
                store,
                &user.username,
                role,
                None,
                now(),
            ))?;
            Ok(format!("user {} role={}", updated.username, updated.role))
        }
        Effect::DeleteUser { id, username } => {
            ctrl(control::user_action(
                store,
                config,
                *id,
                control::UserAction::Delete,
                None,
                now(),
            ))?;
            Ok(format!("soft-delete queued for {username}"))
        }
        Effect::RenameUser {
            user_id,
            username,
            new_username,
        } => {
            let job = ctrl(control::request_rename(
                store,
                config,
                *user_id,
                new_username,
                None,
                now(),
            ))?;
            Ok(format!(
                "rename job {} queued: {username} -> {}",
                job.id, job.new_username
            ))
        }
        Effect::SetDisplayName {
            user_id,
            display_name,
            ..
        } => {
            let user = st(store.user(*user_id))?
                .ok_or_else(|| format!("user {user_id} does not exist"))?;
            let updated = ctrl(control::update_display_name(
                store,
                &user.username,
                display_name,
                None,
                now(),
            ))?;
            Ok(format!(
                "user {} display_name={}",
                updated.username, updated.display_name
            ))
        }
        Effect::SetEmail { user_id, email, .. } => {
            let user = st(store.user(*user_id))?
                .ok_or_else(|| format!("user {user_id} does not exist"))?;
            let updated = ctrl(control::update_email(
                store,
                &user.username,
                email,
                None,
                now(),
            ))?;
            Ok(format!("user {} email={}", updated.username, updated.email))
        }
        Effect::SetUserPackage {
            user_id,
            username,
            package_id,
            package_label,
        } => {
            ctrl(control::set_user_package(
                store,
                config,
                *user_id,
                *package_id,
                None,
                now(),
            ))?;
            if package_id.is_some() {
                Ok(format!("{username} assigned package {package_label}"))
            } else {
                Ok(format!("{username} package cleared"))
            }
        }
        Effect::SetUserOverrides {
            user_id,
            username,
            patch,
            clear_all,
        } => {
            ctrl(control::update_user_overrides(
                store,
                config,
                *user_id,
                patch,
                *clear_all,
                None,
                now(),
            ))?;
            Ok(format!("overrides updated for {username}"))
        }
        Effect::AddPackage { fields } => {
            let package = ctrl(control::add_package(store, config, fields, None, now()))?;
            Ok(format!(
                "package {} created (id {})",
                package.name, package.id
            ))
        }
        Effect::UpdatePackage { id, fields, .. } => {
            let package = ctrl(control::update_package(
                store,
                config,
                *id,
                fields,
                None,
                now(),
            ))?;
            Ok(format!("package {} updated", package.name))
        }
        Effect::RemovePackage { id, name } => {
            ctrl(control::remove_package(store, *id, None, now()))?;
            Ok(format!("package {name} removed"))
        }
        Effect::AddDomain {
            user_id,
            username,
            host,
            options,
        } => {
            let domain = ctrl(control::create_domain_with_options(
                store,
                config,
                *user_id,
                host,
                options,
                None,
                now(),
            ))?;
            Ok(format!(
                "domain {} added for {username} (kind {} status {})",
                domain.host, domain.target_kind, domain.status
            ))
        }
        Effect::UpdateDomain {
            user_id,
            username,
            host,
            options,
        } => {
            let domain = ctrl(control::update_domain_with_options(
                store,
                config,
                *user_id,
                host,
                options,
                None,
                now(),
            ))?;
            Ok(format!(
                "domain {} updated for {username} (kind {} web_path {} php {})",
                domain.host, domain.target_kind, domain.web_path, domain.php
            ))
        }
        Effect::VerifyDomain { username, host, .. } => {
            let (host, _) = ctrl(control::verify_domain(store, config, host, None, now()))?;
            Ok(format!("verification queued for {host} ({username})"))
        }
        Effect::SetCustomTls {
            user_id,
            username,
            host,
            cert_pem,
            key_pem,
        } => {
            let domain = ctrl(control::set_domain_custom_tls(
                store,
                config,
                *user_id,
                host,
                cert_pem,
                key_pem,
                None,
                now(),
            ))?;
            Ok(format!(
                "domain {} custom TLS updated for {username} (source {} status {})",
                domain.host, domain.tls_source, domain.tls_status
            ))
        }
        Effect::RemoveDomain { username, host, .. } => {
            let (host, _) = ctrl(control::delete_domain(store, config, host, None, now()))?;
            Ok(format!("domain {host} removed for {username}"))
        }
        Effect::AddKey {
            user_id,
            username,
            name,
            public_key,
        } => {
            let key = ctrl(control::add_user_key(
                store,
                config,
                *user_id,
                name,
                public_key,
                None,
                now(),
            ))?;
            Ok(format!(
                "key {} ({}) added for {username}",
                key.id, key.name
            ))
        }
        Effect::RemoveKey {
            user_id,
            username,
            key_id,
            name,
        } => {
            ctrl(control::remove_user_key(
                store,
                config,
                *user_id,
                *key_id,
                None,
                now(),
            ))?;
            Ok(format!("key {key_id} ({name}) removed from {username}"))
        }
        Effect::AddDatabase {
            user_id,
            username,
            name,
            password_user,
        } => {
            let database = ctrl(control::add_user_database(
                store,
                config,
                *user_id,
                name,
                *password_user,
                None,
                now(),
            ))?;
            Ok(format!(
                "database {} (id {}) created for {username}",
                database.name, database.id
            ))
        }
        Effect::RemoveDatabase {
            user_id,
            username,
            database_id,
            name,
        } => {
            ctrl(control::delete_user_database(
                store,
                config,
                *user_id,
                *database_id,
                None,
                now(),
            ))?;
            Ok(format!(
                "database {name} ({database_id}) queued for deletion for {username}"
            ))
        }
        Effect::SetDatabasePassword {
            user_id,
            username,
            database_id,
            name,
            enabled,
        } => {
            ctrl(control::set_database_password_user(
                store,
                config,
                *user_id,
                *database_id,
                *enabled,
                None,
                now(),
            ))?;
            Ok(format!(
                "database {name} password_user={enabled} for {username}"
            ))
        }
        Effect::RotateDatabasePassword {
            user_id,
            username,
            database_id,
            name,
        } => {
            let credentials = ctrl(control::rotate_database_password(
                store,
                config,
                *user_id,
                *database_id,
                None,
                now(),
            ))?;
            Ok(format!(
                "rotated {name} for {username}: {} password={} version={}",
                credentials.username, credentials.password, credentials.version
            ))
        }
        Effect::RevealDatabasePassword {
            user_id,
            username,
            database_id,
            name,
        } => {
            let credentials = ctrl(control::reveal_database_password(
                store,
                config,
                *user_id,
                *database_id,
                None,
                now(),
            ))?;
            Ok(format!(
                "{username} {name}: {} password={} version={}",
                credentials.username, credentials.password, credentials.version
            ))
        }
        Effect::AddBackup {
            user_id,
            username,
            database_id,
            label,
            size_bytes,
            checksum_sha256,
            status,
        } => {
            let backup = ctrl(control::add_database_backup(
                store,
                *user_id,
                *database_id,
                label,
                *size_bytes,
                checksum_sha256.as_deref(),
                status.as_deref(),
                None,
                now(),
            ))?;
            Ok(format!(
                "backup {} recorded for {username} database {database_id}",
                backup.id
            ))
        }
        Effect::RemoveBackup {
            user_id,
            username,
            database_id,
            database_name,
            backup_id,
        } => {
            ctrl(control::remove_database_backup(
                store,
                *user_id,
                *database_id,
                *backup_id,
                None,
                now(),
            ))?;
            Ok(format!(
                "backup {backup_id} removed from {username}/{database_name}"
            ))
        }
        Effect::CreateAccountBackup { user_id, username } => {
            let job = ctrl(control::create_account_backup(
                store,
                config,
                *user_id,
                None,
                now(),
            ))?;
            Ok(format!(
                "backup job {} queued for {username} ({})",
                job.id, job.status
            ))
        }
        Effect::RestoreAccountBackup {
            user_id,
            username,
            backup_id,
            archive_path,
        } => {
            let job = ctrl(control::restore_account_backup(
                store,
                config,
                *user_id,
                *backup_id,
                archive_path.as_deref(),
                true,
                None,
                now(),
            ))?;
            Ok(format!(
                "restore job {} queued for {username} from {} ({})",
                job.id, job.archive_path, job.status
            ))
        }
        Effect::AddCronJob {
            user_id,
            username,
            schedule,
            command,
            enabled,
            timeout_seconds,
            memory_mb,
        } => {
            let job = ctrl(control::add_cron_job(
                store,
                config,
                *user_id,
                &control::CronJobFields {
                    schedule: Some(schedule),
                    command: Some(command),
                    enabled: Some(*enabled),
                    timeout_seconds: *timeout_seconds,
                    memory_mb: *memory_mb,
                },
                None,
                now(),
            ))?;
            Ok(format!("cron job {} added for {username}", job.id))
        }
        Effect::UpdateCronJob {
            user_id,
            username,
            job_id,
            schedule,
            command,
            enabled,
            timeout_seconds,
            memory_mb,
        } => {
            let job = ctrl(control::update_cron_job(
                store,
                config,
                *user_id,
                *job_id,
                &control::CronJobFields {
                    schedule: schedule.as_deref(),
                    command: command.as_deref(),
                    enabled: *enabled,
                    timeout_seconds: *timeout_seconds,
                    memory_mb: *memory_mb,
                },
                None,
                now(),
            ))?;
            Ok(format!(
                "cron job {} updated for {username} (enabled={})",
                job.id, job.enabled
            ))
        }
        Effect::RemoveCronJob {
            user_id,
            username,
            job_id,
        } => {
            ctrl(control::remove_cron_job(
                store,
                config,
                *user_id,
                *job_id,
                None,
                now(),
            ))?;
            Ok(format!("cron job {job_id} removed from {username}"))
        }
        Effect::AddApp {
            user_id,
            username,
            fields,
        } => {
            let app = ctrl(control::add_app(
                store,
                config,
                *user_id,
                fields,
                None,
                now(),
            ))?;
            Ok(format!("app {} added for {username}", app.name))
        }
        Effect::UpdateApp {
            user_id,
            username,
            app_id,
            fields,
        } => {
            let app = ctrl(control::update_app(
                store,
                config,
                *user_id,
                *app_id,
                fields,
                None,
                now(),
            ))?;
            Ok(format!("app {} updated for {username}", app.name))
        }
        Effect::DeleteApp {
            user_id,
            username,
            app_id,
            name,
        } => {
            ctrl(control::delete_app(
                store,
                config,
                *user_id,
                *app_id,
                None,
                now(),
            ))?;
            Ok(format!("app {name} deleted for {username}"))
        }
        Effect::AppAction {
            user_id,
            username,
            app_id,
            name,
            action,
        } => {
            ctrl(control::app_action(
                store,
                config,
                *user_id,
                *app_id,
                action,
                None,
                now(),
            ))?;
            Ok(format!("app {name} {action} queued for {username}"))
        }
        Effect::AddDomainRoute {
            user_id,
            username,
            host,
            options,
        } => {
            let route = ctrl(control::add_domain_route(
                store,
                config,
                *user_id,
                host,
                options,
                None,
                now(),
            ))?;
            Ok(format!(
                "route {} mounted on {host} for {username}",
                route.path_prefix
            ))
        }
        Effect::DeleteDomainRoute {
            user_id,
            username,
            host,
            route_id,
        } => {
            ctrl(control::delete_domain_route(
                store,
                config,
                *user_id,
                host,
                *route_id,
                None,
                now(),
            ))?;
            Ok(format!("route {route_id} removed from {host} ({username})"))
        }
    }
}
