//! Hosting-user endpoints: profile, lifecycle, keys, databases, cron, domains.

use serde_json::{json, Value};

use super::{
    field_str, field_str_value, field_u64_value, idempotency_key, map_control, now, object, only,
    require_csrf, ApiError, App,
};
use crate::{auth, control, hosting, present, store};

impl App {
    pub(super) fn list_users(
        &mut self,
        request: &super::Request,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        self.require_root(&auth)?;
        let users = self.store.users().map_err(super::map_store)?;
        Ok(super::Response::json(
            200,
            json!(users.iter().map(present::user).collect::<Vec<_>>()),
        ))
    }

    pub(super) fn create_user(
        &mut self,
        request: &super::Request,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        self.require_root(&auth)?;
        require_csrf(&auth, request)?;
        let key = idempotency_key(request)?;
        if let Some((status, body)) = self
            .store
            .idempotent(auth.user.id, key)
            .map_err(ApiError::internal)?
        {
            return Ok(super::Response {
                status: u16::try_from(status).map_err(ApiError::internal)?,
                body,
                content_type: None,
                set_cookie: None,
                www_authenticate: None,
            });
        }
        let body = object(request)?;
        only(
            &body,
            &[
                "username",
                "display_name",
                "email",
                "password",
                "role",
                "php",
                "quota_mb",
                "quota_inodes",
                "bandwidth_mb",
                "max_domains",
                "max_databases",
                "max_ssh_keys",
                "max_cron_jobs",
                "package_id",
                "allow_weak_password",
            ],
        )?;
        self.store
            .prune_idempotency(now() - super::IDEMPOTENCY_RETENTION)
            .map_err(ApiError::internal)?;
        let username = hosting::validate_username(field_str(&body, "username")?)
            .map_err(|error| ApiError::bad(error.to_string()))?;
        let password = field_str(&body, "password")?;
        let allow_weak_password = match body.get("allow_weak_password") {
            Some(value) => value
                .as_bool()
                .ok_or_else(|| ApiError::bad("`allow_weak_password` must be a boolean"))?,
            None => false,
        };
        auth::validate_password_with_policy(password, allow_weak_password)
            .map_err(ApiError::bad)?;
        let role = match body.get("role") {
            Some(value) => field_str_value(value, "role")?.to_string(),
            None => "user".to_string(),
        };
        auth::validate_role(&role).map_err(ApiError::bad)?;
        let package_id = match body.get("package_id") {
            Some(serde_json::Value::Null) | None => None,
            Some(value) => {
                let value = field_u64_value(value, "package_id")?;
                Some(i64::try_from(value).map_err(|_| ApiError::bad("`package_id` is too large"))?)
            }
        };
        let explicit_php = body.get("php").is_some();
        let php = match body.get("php") {
            Some(value) => field_str_value(value, "php")?.to_string(),
            None => self
                .config
                .php_versions
                .first()
                .cloned()
                .ok_or_else(|| ApiError::bad("no PHP versions are configured"))?,
        };
        hosting::validate_php(&php).map_err(|error| ApiError::bad(error.to_string()))?;
        let explicit_quota = body.get("quota_mb").is_some();
        let quota_mb = match body.get("quota_mb") {
            Some(value) => field_u64_value(value, "quota_mb")?,
            None => 0,
        };
        let quota_inodes = match body.get("quota_inodes") {
            Some(value) => Some(field_u64_value(value, "quota_inodes")?),
            None => None,
        };
        let bandwidth_mb = match body.get("bandwidth_mb") {
            Some(value) => Some(field_u64_value(value, "bandwidth_mb")?),
            None => None,
        };
        let max_domains = optional_u32(&body, "max_domains")?;
        let max_databases = optional_u32(&body, "max_databases")?;
        let max_ssh_keys = optional_u32(&body, "max_ssh_keys")?;
        let max_cron_jobs = optional_u32(&body, "max_cron_jobs")?;
        let mut overrides = crate::packages::UserOverrides {
            quota_inodes,
            bandwidth_mb,
            max_domains,
            max_databases,
            max_ssh_keys,
            max_cron_jobs,
            ..crate::packages::UserOverrides::default()
        };
        if package_id.is_some() {
            if explicit_php {
                overrides.php = Some(php.clone());
            }
            if explicit_quota {
                overrides.quota_mb = Some(quota_mb);
            }
        }
        let display_name = match body.get("display_name") {
            Some(value) => field_str_value(value, "display_name")?.to_string(),
            None => String::new(),
        };
        let email = match body.get("email") {
            Some(value) => hosting::validate_email(field_str_value(value, "email")?)
                .map_err(|error| ApiError::bad(error.to_string()))?,
            None => String::new(),
        };
        let hash = auth::hash_password(password).map_err(ApiError::internal)?;
        let created_at = now();
        let user = control::create_user(
            &mut self.store,
            &self.config,
            &store::NewUser {
                username,
                display_name,
                email,
                role,
                php,
                quota_mb,
            },
            &hash,
            password,
            allow_weak_password,
            package_id,
            &overrides,
            Some(auth.user.id),
            created_at,
        )
        .map_err(map_control)?;
        let response = super::Response::json(201, present::user(&user));
        self.store
            .remember_idempotent(auth.user.id, key, created_at, 201, &response.body)
            .map_err(ApiError::internal)?;
        Ok(response)
    }

    pub(super) fn get_user(
        &mut self,
        request: &super::Request,
        id: &str,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        let user = self.user_target(&auth, super::parse_user_id(id)?)?;
        Ok(super::Response::json(200, present::user(&user)))
    }

    pub(super) fn update_user(
        &mut self,
        request: &super::Request,
        id: &str,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        self.require_root(&auth)?;
        require_csrf(&auth, request)?;
        let id = super::parse_user_id(id)?;
        let target = self
            .store
            .user(id)
            .map_err(super::map_store)?
            .ok_or_else(ApiError::not_found)?;
        let body = object(request)?;
        only(
            &body,
            &["password", "role", "disabled", "display_name", "email"],
        )?;
        let changes = body
            .keys()
            .filter(|key| {
                matches!(
                    key.as_str(),
                    "password" | "role" | "disabled" | "display_name" | "email"
                )
            })
            .count();
        if changes != 1 {
            return Err(ApiError::bad(
                "provide exactly one of `password`, `role`, `disabled`, `display_name` or `email`",
            ));
        }
        let user = if let Some(value) = body.get("password") {
            let password = field_str_value(value, "password")?;
            control::set_user_password(
                &mut self.store,
                &self.config,
                target.id,
                password,
                Some(auth.user.id),
                now(),
            )
            .map_err(map_control)?;
            self.store
                .user(id)
                .map_err(super::map_store)?
                .ok_or_else(ApiError::not_found)?
        } else if let Some(value) = body.get("role") {
            let role = field_str_value(value, "role")?;
            control::set_user_role(
                &mut self.store,
                &target.username,
                role,
                Some(auth.user.id),
                now(),
            )
            .map_err(map_control)?
        } else if let Some(value) = body.get("disabled") {
            let disabled = value
                .as_bool()
                .ok_or_else(|| ApiError::bad("`disabled` must be a boolean"))?;
            control::set_user_disabled(
                &mut self.store,
                &target.username,
                disabled,
                Some(auth.user.id),
                now(),
            )
            .map_err(map_control)?
        } else if let Some(value) = body.get("display_name") {
            let display_name = field_str_value(value, "display_name")?;
            control::update_display_name(
                &mut self.store,
                &target.username,
                display_name,
                Some(auth.user.id),
                now(),
            )
            .map_err(map_control)?
        } else if let Some(value) = body.get("email") {
            let email = field_str_value(value, "email")?;
            control::update_email(
                &mut self.store,
                &target.username,
                email,
                Some(auth.user.id),
                now(),
            )
            .map_err(map_control)?
        } else {
            target
        };
        Ok(super::Response::json(200, present::user(&user)))
    }

    pub(super) fn request_user_rename(
        &mut self,
        request: &super::Request,
        id: &str,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        self.require_root(&auth)?;
        require_csrf(&auth, request)?;
        let id = super::parse_user_id(id)?;
        let body = object(request)?;
        only(&body, &["new_username", "confirm"])?;
        let new_username = field_str(&body, "new_username")?;
        let confirm = body
            .get("confirm")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
        if !confirm {
            return Err(ApiError::bad("rename requires `confirm: true`"));
        }
        let job = control::request_rename(
            &mut self.store,
            &self.config,
            id,
            new_username,
            Some(auth.user.id),
            now(),
        )
        .map_err(map_control)?;
        Ok(super::Response::json(202, present::rename_job(&job)))
    }

    pub(super) fn get_user_rename(
        &mut self,
        request: &super::Request,
        id: &str,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        self.require_root(&auth)?;
        let id = super::parse_user_id(id)?;
        if self.store.user(id).map_err(super::map_store)?.is_none() {
            return Err(ApiError::not_found());
        }
        let job = self
            .store
            .latest_rename_job(id)
            .map_err(super::map_store)?
            .ok_or_else(ApiError::not_found)?;
        Ok(super::Response::json(200, present::rename_job(&job)))
    }

    pub(super) fn user_action(
        &mut self,
        request: &super::Request,
        id: &str,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        require_csrf(&auth, request)?;
        let id = super::parse_user_id(id)?;
        let body = object(request)?;
        only(&body, &["action", "confirm", "reason"])?;
        let reason = match body.get("reason") {
            None | Some(Value::Null) => "",
            Some(value) => value
                .as_str()
                .ok_or_else(|| ApiError::bad("`reason` must be a string"))?,
        };
        let action_name = field_str(&body, "action")?;
        self.user_target(&auth, id)?;
        let user = match action_name {
            "start" => control::user_action(
                &mut self.store,
                &self.config,
                id,
                control::UserAction::Start,
                Some(auth.user.id),
                now(),
            ),
            "stop" => control::user_action(
                &mut self.store,
                &self.config,
                id,
                control::UserAction::Stop,
                Some(auth.user.id),
                now(),
            ),
            "delete" => {
                self.require_root(&auth)?;
                if body.get("confirm").and_then(Value::as_bool) != Some(true) {
                    return Err(ApiError::bad("delete requires `confirm: true`"));
                }
                control::user_action(
                    &mut self.store,
                    &self.config,
                    id,
                    control::UserAction::Delete,
                    Some(auth.user.id),
                    now(),
                )
            }
            "suspend" => {
                self.require_root(&auth)?;
                control::suspend_user(
                    &mut self.store,
                    &self.config,
                    id,
                    reason,
                    Some(auth.user.id),
                    now(),
                )
            }
            "resume" => {
                self.require_root(&auth)?;
                control::resume_user(&mut self.store, &self.config, id, Some(auth.user.id), now())
            }
            _ => {
                return Err(ApiError::bad(
                    "action must be start, stop, suspend, resume or delete",
                ))
            }
        }
        .map_err(map_control)?;
        Ok(super::Response::json(200, present::user(&user)))
    }

    pub(super) fn list_user_keys(
        &mut self,
        request: &super::Request,
        id: &str,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        let user = self.user_target(&auth, super::parse_user_id(id)?)?;
        let keys = self.store.user_keys(user.id).map_err(super::map_store)?;
        Ok(super::Response::json(
            200,
            json!(keys.iter().map(present::user_key).collect::<Vec<_>>()),
        ))
    }

    pub(super) fn add_user_key(
        &mut self,
        request: &super::Request,
        id: &str,
    ) -> Result<super::Response, ApiError> {
        let id = super::parse_user_id(id)?;
        let auth = self.authorize_own_or_root(request, id)?;
        require_csrf(&auth, request)?;
        self.user_target(&auth, id)?;
        let body = object(request)?;
        only(&body, &["name", "public_key"])?;
        let name = field_str(&body, "name")?;
        let public_key = field_str(&body, "public_key")?;
        let key = control::add_user_key(
            &mut self.store,
            &self.config,
            id,
            name,
            public_key,
            Some(auth.user.id),
            now(),
        )
        .map_err(map_control)?;
        Ok(super::Response::json(201, present::user_key(&key)))
    }

    pub(super) fn remove_user_key(
        &mut self,
        request: &super::Request,
        id: &str,
        key_id: &str,
    ) -> Result<super::Response, ApiError> {
        let id = super::parse_user_id(id)?;
        let auth = self.authorize_own_or_root(request, id)?;
        require_csrf(&auth, request)?;
        self.user_target(&auth, id)?;
        let key_id = parse_positive_id(key_id)?;
        control::remove_user_key(
            &mut self.store,
            &self.config,
            id,
            key_id,
            Some(auth.user.id),
            now(),
        )
        .map_err(map_control)?;
        Ok(super::Response::json(
            200,
            json!({ "id": key_id, "removed": true }),
        ))
    }

    pub(super) fn list_user_databases(
        &mut self,
        request: &super::Request,
        id: &str,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        let user = self.user_target(&auth, super::parse_user_id(id)?)?;
        let databases: Vec<store::UserDatabase> = self
            .store
            .user_databases(user.id)
            .map_err(super::map_store)?
            .into_iter()
            .filter(|database| database.state == "active")
            .collect();
        Ok(super::Response::json(
            200,
            json!(databases
                .iter()
                .map(present::user_database)
                .collect::<Vec<_>>()),
        ))
    }

    pub(super) fn add_user_database(
        &mut self,
        request: &super::Request,
        id: &str,
    ) -> Result<super::Response, ApiError> {
        let id = super::parse_user_id(id)?;
        let auth = self.authorize_own_or_root(request, id)?;
        require_csrf(&auth, request)?;
        self.user_target(&auth, id)?;
        let body = object(request)?;
        only(&body, &["name", "password_user"])?;
        let name = field_str(&body, "name")?;
        let password_user = match body.get("password_user") {
            Some(value) => value
                .as_bool()
                .ok_or_else(|| ApiError::bad("`password_user` must be a boolean"))?,
            None => false,
        };
        let database = control::add_user_database(
            &mut self.store,
            &self.config,
            id,
            name,
            password_user,
            Some(auth.user.id),
            now(),
        )
        .map_err(map_control)?;
        Ok(super::Response::json(
            201,
            present::user_database(&database),
        ))
    }

    pub(super) fn update_user_database(
        &mut self,
        request: &super::Request,
        id: &str,
        database_id: &str,
    ) -> Result<super::Response, ApiError> {
        let id = super::parse_user_id(id)?;
        let auth = self.authorize_own_or_root(request, id)?;
        require_csrf(&auth, request)?;
        self.user_target(&auth, id)?;
        let database_id = parse_positive_id(database_id)?;
        let body = object(request)?;
        only(&body, &["password_user"])?;
        let enabled = body
            .get("password_user")
            .ok_or_else(|| ApiError::bad("missing `password_user`"))?
            .as_bool()
            .ok_or_else(|| ApiError::bad("`password_user` must be a boolean"))?;
        let database = control::set_database_password_user(
            &mut self.store,
            &self.config,
            id,
            database_id,
            enabled,
            Some(auth.user.id),
            now(),
        )
        .map_err(map_control)?;
        Ok(super::Response::json(
            200,
            present::user_database(&database),
        ))
    }

    pub(super) fn get_user_database_password(
        &mut self,
        request: &super::Request,
        id: &str,
        database_id: &str,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        let id = super::parse_user_id(id)?;
        let user = self.user_target(&auth, id)?;
        let database_id = parse_positive_id(database_id)?;
        let credentials = control::reveal_database_password(
            &mut self.store,
            &self.config,
            user.id,
            database_id,
            Some(auth.user.id),
            now(),
        )
        .map_err(map_control)?;
        Ok(super::Response::json(
            200,
            present::database_credentials(&credentials),
        ))
    }

    pub(super) fn rotate_user_database_password(
        &mut self,
        request: &super::Request,
        id: &str,
        database_id: &str,
    ) -> Result<super::Response, ApiError> {
        let id = super::parse_user_id(id)?;
        let auth = self.authorize_own_or_root(request, id)?;
        require_csrf(&auth, request)?;
        self.user_target(&auth, id)?;
        let database_id = parse_positive_id(database_id)?;
        let body = object(request)?;
        only(&body, &[])?;
        let credentials = control::rotate_database_password(
            &mut self.store,
            &self.config,
            id,
            database_id,
            Some(auth.user.id),
            now(),
        )
        .map_err(map_control)?;
        Ok(super::Response::json(
            200,
            present::database_credentials(&credentials),
        ))
    }

    pub(super) fn list_database_backups(
        &mut self,
        request: &super::Request,
        id: &str,
        database_id: &str,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        let id = super::parse_user_id(id)?;
        let user = self.user_target(&auth, id)?;
        let database_id = parse_positive_id(database_id)?;
        let backups = control::list_database_backups(&self.store, user.id, database_id)
            .map_err(map_control)?;
        Ok(super::Response::json(
            200,
            json!(backups
                .iter()
                .map(present::database_backup)
                .collect::<Vec<_>>()),
        ))
    }

    pub(super) fn add_database_backup(
        &mut self,
        request: &super::Request,
        id: &str,
        database_id: &str,
    ) -> Result<super::Response, ApiError> {
        let id = super::parse_user_id(id)?;
        let auth = self.authorize_own_or_root(request, id)?;
        require_csrf(&auth, request)?;
        self.user_target(&auth, id)?;
        let database_id = parse_positive_id(database_id)?;
        let body = object(request)?;
        only(&body, &["label", "size_bytes", "checksum_sha256", "status"])?;
        let label = field_str(&body, "label")?;
        let size_bytes = match body.get("size_bytes") {
            Some(value) => field_u64_value(value, "size_bytes")?,
            None => 0,
        };
        let checksum = match body.get("checksum_sha256") {
            Some(value) => Some(field_str_value(value, "checksum_sha256")?),
            None => None,
        };
        let status = match body.get("status") {
            Some(value) => Some(field_str_value(value, "status")?),
            None => None,
        };
        let backup = control::add_database_backup(
            &mut self.store,
            id,
            database_id,
            label,
            size_bytes,
            checksum,
            status,
            Some(auth.user.id),
            now(),
        )
        .map_err(map_control)?;
        Ok(super::Response::json(
            201,
            present::database_backup(&backup),
        ))
    }

    pub(super) fn remove_database_backup(
        &mut self,
        request: &super::Request,
        id: &str,
        database_id: &str,
        backup_id: &str,
    ) -> Result<super::Response, ApiError> {
        let id = super::parse_user_id(id)?;
        let auth = self.authorize_own_or_root(request, id)?;
        require_csrf(&auth, request)?;
        self.user_target(&auth, id)?;
        let database_id = parse_positive_id(database_id)?;
        let backup_id = parse_positive_id(backup_id)?;
        control::remove_database_backup(
            &mut self.store,
            id,
            database_id,
            backup_id,
            Some(auth.user.id),
            now(),
        )
        .map_err(map_control)?;
        Ok(super::Response::json(
            200,
            json!({ "id": backup_id, "removed": true }),
        ))
    }

    pub(super) fn remove_user_database(
        &mut self,
        request: &super::Request,
        id: &str,
        database_id: &str,
    ) -> Result<super::Response, ApiError> {
        let id = super::parse_user_id(id)?;
        let auth = self.authorize_own_or_root(request, id)?;
        require_csrf(&auth, request)?;
        self.user_target(&auth, id)?;
        let database_id = parse_positive_id(database_id)?;
        control::delete_user_database(
            &mut self.store,
            &self.config,
            id,
            database_id,
            Some(auth.user.id),
            now(),
        )
        .map_err(map_control)?;
        Ok(super::Response::json(
            200,
            json!({ "id": database_id, "deleting": true }),
        ))
    }

    pub(super) fn list_cron_jobs(
        &mut self,
        request: &super::Request,
        id: &str,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        let user = self.user_target(&auth, super::parse_user_id(id)?)?;
        let jobs = self.store.cron_jobs(user.id).map_err(super::map_store)?;
        Ok(super::Response::json(
            200,
            json!(jobs.iter().map(present::cron_job).collect::<Vec<_>>()),
        ))
    }

    pub(super) fn add_cron_job(
        &mut self,
        request: &super::Request,
        id: &str,
    ) -> Result<super::Response, ApiError> {
        let id = super::parse_user_id(id)?;
        let auth = self.authorize_own_or_root(request, id)?;
        require_csrf(&auth, request)?;
        self.user_target(&auth, id)?;
        let body = object(request)?;
        only(
            &body,
            &[
                "schedule",
                "command",
                "enabled",
                "timeout_seconds",
                "memory_mb",
            ],
        )?;
        let schedule = field_str(&body, "schedule")?;
        let command = field_str(&body, "command")?;
        let enabled = match body.get("enabled") {
            Some(value) => value
                .as_bool()
                .ok_or_else(|| ApiError::bad("`enabled` must be a boolean"))?,
            None => true,
        };
        let timeout_seconds = optional_u32(&body, "timeout_seconds")?;
        let memory_mb = optional_u32(&body, "memory_mb")?;
        let job = control::add_cron_job(
            &mut self.store,
            &self.config,
            id,
            &control::CronJobFields {
                schedule: Some(schedule),
                command: Some(command),
                enabled: Some(enabled),
                timeout_seconds,
                memory_mb,
            },
            Some(auth.user.id),
            now(),
        )
        .map_err(map_control)?;
        Ok(super::Response::json(201, present::cron_job(&job)))
    }

    pub(super) fn update_cron_job(
        &mut self,
        request: &super::Request,
        id: &str,
        job_id: &str,
    ) -> Result<super::Response, ApiError> {
        let id = super::parse_user_id(id)?;
        let auth = self.authorize_own_or_root(request, id)?;
        require_csrf(&auth, request)?;
        self.user_target(&auth, id)?;
        let job_id = parse_positive_id(job_id)?;
        let body = object(request)?;
        only(
            &body,
            &[
                "schedule",
                "command",
                "enabled",
                "timeout_seconds",
                "memory_mb",
            ],
        )?;
        if body.is_empty() {
            return Err(ApiError::bad(
                "provide at least one of `schedule`, `command`, `enabled`, `timeout_seconds` or `memory_mb`",
            ));
        }
        let schedule = match body.get("schedule") {
            Some(value) => Some(field_str_value(value, "schedule")?),
            None => None,
        };
        let command = match body.get("command") {
            Some(value) => Some(field_str_value(value, "command")?),
            None => None,
        };
        let enabled = match body.get("enabled") {
            Some(value) => Some(
                value
                    .as_bool()
                    .ok_or_else(|| ApiError::bad("`enabled` must be a boolean"))?,
            ),
            None => None,
        };
        let timeout_seconds = optional_u32(&body, "timeout_seconds")?;
        let memory_mb = optional_u32(&body, "memory_mb")?;
        let job = control::update_cron_job(
            &mut self.store,
            &self.config,
            id,
            job_id,
            &control::CronJobFields {
                schedule,
                command,
                enabled,
                timeout_seconds,
                memory_mb,
            },
            Some(auth.user.id),
            now(),
        )
        .map_err(map_control)?;
        Ok(super::Response::json(200, present::cron_job(&job)))
    }

    pub(super) fn remove_cron_job(
        &mut self,
        request: &super::Request,
        id: &str,
        job_id: &str,
    ) -> Result<super::Response, ApiError> {
        let id = super::parse_user_id(id)?;
        let auth = self.authorize_own_or_root(request, id)?;
        require_csrf(&auth, request)?;
        self.user_target(&auth, id)?;
        let job_id = parse_positive_id(job_id)?;
        control::remove_cron_job(
            &mut self.store,
            &self.config,
            id,
            job_id,
            Some(auth.user.id),
            now(),
        )
        .map_err(map_control)?;
        Ok(super::Response::json(
            200,
            json!({ "id": job_id, "removed": true }),
        ))
    }

    pub(super) fn list_user_domains(
        &mut self,
        request: &super::Request,
        id: &str,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        let user = self.user_target(&auth, super::parse_user_id(id)?)?;
        let domains: Vec<store::Domain> = self
            .store
            .domains()
            .map_err(super::map_store)?
            .into_iter()
            .filter(|domain| domain.user_id == user.id)
            .collect();
        Ok(super::Response::json(
            200,
            json!(domains.iter().map(present::domain).collect::<Vec<_>>()),
        ))
    }

    pub(super) fn get_user_domain(
        &mut self,
        request: &super::Request,
        id: &str,
        host: &str,
    ) -> Result<super::Response, ApiError> {
        let id = super::parse_user_id(id)?;
        let auth = self.authorize_own_or_root(request, id)?;
        let domain = self.owned_domain(&auth, id, host)?;
        Ok(super::Response::json(200, present::domain(&domain)))
    }

    pub(super) fn create_user_domain(
        &mut self,
        request: &super::Request,
        id: &str,
    ) -> Result<super::Response, ApiError> {
        let id = super::parse_user_id(id)?;
        let auth = self.authorize_own_or_root(request, id)?;
        require_csrf(&auth, request)?;
        self.user_target(&auth, id)?;
        let body = object(request)?;
        only(
            &body,
            &[
                "host",
                "target_kind",
                "web_path",
                "php",
                "php_settings_json",
                "php_extensions_json",
                "spa_fallback",
                "app_id",
                "target_port",
                "tls_mode",
            ],
        )?;
        let host = field_str(&body, "host")?;
        let options = domain_options(&body)?;
        let domain = control::create_domain_with_options(
            &mut self.store,
            &self.config,
            id,
            host,
            &options,
            Some(auth.user.id),
            now(),
        )
        .map_err(map_control)?;
        Ok(super::Response::json(201, present::domain(&domain)))
    }

    pub(super) fn update_user_domain(
        &mut self,
        request: &super::Request,
        id: &str,
        host: &str,
    ) -> Result<super::Response, ApiError> {
        let id = super::parse_user_id(id)?;
        let auth = self.authorize_own_or_root(request, id)?;
        require_csrf(&auth, request)?;
        let domain = self.owned_domain(&auth, id, host)?;
        let body = object(request)?;
        only(
            &body,
            &[
                "target_kind",
                "web_path",
                "php",
                "php_settings_json",
                "php_extensions_json",
                "spa_fallback",
                "app_id",
                "target_port",
                "tls_mode",
            ],
        )?;
        if body.is_empty() {
            return Err(ApiError::bad("provide at least one domain field to update"));
        }
        let options = domain_options(&body)?;
        let domain = control::update_domain_with_options(
            &mut self.store,
            &self.config,
            id,
            &domain.host,
            &options,
            Some(auth.user.id),
            now(),
        )
        .map_err(map_control)?;
        Ok(super::Response::json(200, present::domain(&domain)))
    }

    pub(super) fn verify_user_domain(
        &mut self,
        request: &super::Request,
        id: &str,
        host: &str,
    ) -> Result<super::Response, ApiError> {
        let id = super::parse_user_id(id)?;
        let auth = self.authorize_own_or_root(request, id)?;
        require_csrf(&auth, request)?;
        let domain = self.owned_domain(&auth, id, host)?;
        let (host, user_id) = control::verify_domain(
            &mut self.store,
            &self.config,
            &domain.host,
            Some(auth.user.id),
            now(),
        )
        .map_err(map_control)?;
        Ok(super::Response::json(
            200,
            json!({ "host": host, "user_id": user_id, "queued": true }),
        ))
    }

    pub(super) fn set_user_domain_custom_tls(
        &mut self,
        request: &super::Request,
        id: &str,
        host: &str,
    ) -> Result<super::Response, ApiError> {
        let id = super::parse_user_id(id)?;
        let auth = self.authorize_own_or_root(request, id)?;
        require_csrf(&auth, request)?;
        let domain = self.owned_domain(&auth, id, host)?;
        let body = object(request)?;
        only(&body, &["cert_pem", "key_pem"])?;
        let cert_pem = field_str(&body, "cert_pem")?;
        let key_pem = field_str(&body, "key_pem")?;
        let domain = control::set_domain_custom_tls(
            &mut self.store,
            &self.config,
            id,
            &domain.host,
            cert_pem,
            key_pem,
            Some(auth.user.id),
            now(),
        )
        .map_err(map_control)?;
        Ok(super::Response::json(200, present::domain(&domain)))
    }

    pub(super) fn delete_user_domain(
        &mut self,
        request: &super::Request,
        id: &str,
        host: &str,
    ) -> Result<super::Response, ApiError> {
        let id = super::parse_user_id(id)?;
        let auth = self.authorize_own_or_root(request, id)?;
        require_csrf(&auth, request)?;
        let domain = self.owned_domain(&auth, id, host)?;
        let (host, _) = control::delete_domain(
            &mut self.store,
            &self.config,
            &domain.host,
            Some(auth.user.id),
            now(),
        )
        .map_err(map_control)?;
        Ok(super::Response::json(
            200,
            json!({ "host": host, "removed": true }),
        ))
    }

    pub(super) fn owned_domain(
        &self,
        _auth: &super::Auth,
        user_id: i64,
        host: &str,
    ) -> Result<store::Domain, ApiError> {
        let host = super::parse_domain(host)?;
        let domain = self
            .store
            .domain(&host)
            .map_err(super::map_store)?
            .filter(|domain| domain.user_id == user_id)
            .ok_or_else(ApiError::not_found)?;
        Ok(domain)
    }
}

fn domain_options(
    body: &serde_json::Map<String, Value>,
) -> Result<control::DomainOptions, ApiError> {
    let text = |key: &str| -> Result<Option<String>, ApiError> {
        match body.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(value) => Ok(Some(field_str_value(value, key)?.to_string())),
        }
    };
    let app_id = match body.get("app_id") {
        None | Some(Value::Null) => None,
        Some(value) => {
            let value = field_u64_value(value, "app_id")?;
            Some(i64::try_from(value).map_err(|_| ApiError::bad("`app_id` is too large"))?)
        }
    };
    let target_port = match body.get("target_port") {
        None | Some(Value::Null) => None,
        Some(value) => {
            let value = field_u64_value(value, "target_port")?;
            Some(u16::try_from(value).map_err(|_| ApiError::bad("`target_port` is out of range"))?)
        }
    };
    let spa_fallback = match body.get("spa_fallback") {
        None | Some(Value::Null) => None,
        Some(value) => Some(
            value
                .as_bool()
                .ok_or_else(|| ApiError::bad("`spa_fallback` must be a boolean"))?,
        ),
    };
    Ok(control::DomainOptions {
        target_kind: text("target_kind")?,
        web_path: text("web_path")?,
        php: text("php")?,
        php_settings_json: text("php_settings_json")?,
        php_extensions_json: text("php_extensions_json")?,
        spa_fallback,
        app_id,
        target_port,
        tls_mode: text("tls_mode")?,
    })
}

fn parse_positive_id(value: &str) -> Result<i64, ApiError> {
    value
        .parse::<i64>()
        .ok()
        .filter(|id| *id > 0)
        .ok_or_else(ApiError::not_found)
}

fn optional_u32(
    object: &serde_json::Map<String, serde_json::Value>,
    name: &str,
) -> Result<Option<u32>, ApiError> {
    match object.get(name) {
        Some(value) => {
            let number = value
                .as_u64()
                .ok_or_else(|| ApiError::bad(format!("`{name}` must be a non-negative integer")))?;
            u32::try_from(number)
                .map(Some)
                .map_err(|_| ApiError::bad(format!("`{name}` is too large")))
        }
        None => Ok(None),
    }
}
