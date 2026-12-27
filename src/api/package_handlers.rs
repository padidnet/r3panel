//! Package definitions and per-user limit overrides.

use serde_json::{json, Value};

use super::{
    field_str_value, field_u64_value, map_control, now, object, only, require_csrf, ApiError, App,
};
use crate::packages::PackageFields;
use crate::{control, packages, present};

fn package_fields(
    body: &serde_json::Map<String, Value>,
    existing: Option<&packages::Package>,
) -> Result<PackageFields, ApiError> {
    let name = match body.get("name") {
        Some(value) => field_str_value(value, "name")?.to_string(),
        None => existing
            .map(|package| package.name.clone())
            .ok_or_else(|| ApiError::bad("missing `name`"))?,
    };
    let default_php = match body.get("default_php") {
        Some(value) => field_str_value(value, "default_php")?.to_string(),
        None => existing
            .map(|package| package.default_php.clone())
            .ok_or_else(|| ApiError::bad("missing `default_php`"))?,
    };
    let number = |key: &str, default: u64| -> Result<u64, ApiError> {
        match body.get(key) {
            Some(value) => field_u64_value(value, key),
            None => Ok(default),
        }
    };
    let count = |key: &str, default: u32| -> Result<u32, ApiError> {
        let value = match body.get(key) {
            Some(value) => field_u64_value(value, key)?,
            None => u64::from(default),
        };
        u32::try_from(value).map_err(|_| ApiError::bad(format!("`{key}` is too large")))
    };
    Ok(PackageFields {
        name,
        quota_mb: number("quota_mb", existing.map_or(0, |p| p.quota_mb))?,
        quota_inodes: number("quota_inodes", existing.map_or(0, |p| p.quota_inodes))?,
        bandwidth_mb: number("bandwidth_mb", existing.map_or(0, |p| p.bandwidth_mb))?,
        cpu_quota_percent: count(
            "cpu_quota_percent",
            existing.map_or(0, |p| p.cpu_quota_percent),
        )?,
        memory_limit_mb: number("memory_limit_mb", existing.map_or(0, |p| p.memory_limit_mb))?,
        io_weight: count("io_weight", existing.map_or(0, |p| p.io_weight))?,
        max_processes: count("max_processes", existing.map_or(0, |p| p.max_processes))?,
        bandwidth_rate_kbps: count(
            "bandwidth_rate_kbps",
            existing.map_or(0, |p| p.bandwidth_rate_kbps),
        )?,
        max_domains: count("max_domains", existing.map_or(1, |p| p.max_domains))?,
        max_databases: count("max_databases", existing.map_or(1, |p| p.max_databases))?,
        max_ssh_keys: count("max_ssh_keys", existing.map_or(0, |p| p.max_ssh_keys))?,
        max_cron_jobs: count("max_cron_jobs", existing.map_or(0, |p| p.max_cron_jobs))?,
        sftp_enabled: package_bool(
            &body,
            "sftp_enabled",
            existing.map_or(true, |p| p.sftp_enabled),
        )?,
        webdav_enabled: package_bool(
            &body,
            "webdav_enabled",
            existing.map_or(true, |p| p.webdav_enabled),
        )?,
        ssh_shell_enabled: package_bool(
            &body,
            "ssh_shell_enabled",
            existing.map_or(false, |p| p.ssh_shell_enabled),
        )?,
        php_enabled: package_bool(
            &body,
            "php_enabled",
            existing.map_or(true, |p| p.php_enabled),
        )?,
        php_mode: package_text(
            &body,
            "php_mode",
            existing.map_or("shared", |p| p.php_mode.as_str()),
        )?,
        max_apps: count("max_apps", existing.map_or(0, |p| p.max_apps))?,
        cron_enabled: package_bool(
            &body,
            "cron_enabled",
            existing.map_or(true, |p| p.cron_enabled),
        )?,
        default_php,
    })
}

fn optional_override_u64(
    body: &serde_json::Map<String, Value>,
    key: &str,
) -> Result<Option<Option<u64>>, ApiError> {
    match body.get(key) {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(None)),
        Some(value) => Ok(Some(Some(field_u64_value(value, key)?))),
    }
}

fn optional_override_u32(
    body: &serde_json::Map<String, Value>,
    key: &str,
) -> Result<Option<Option<u32>>, ApiError> {
    match body.get(key) {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(None)),
        Some(value) => {
            let value = field_u64_value(value, key)?;
            let value =
                u32::try_from(value).map_err(|_| ApiError::bad(format!("`{key}` is too large")))?;
            Ok(Some(Some(value)))
        }
    }
}

fn optional_override_bool(
    body: &serde_json::Map<String, Value>,
    key: &str,
) -> Result<Option<Option<bool>>, ApiError> {
    match body.get(key) {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(None)),
        Some(value) => {
            Ok(Some(Some(value.as_bool().ok_or_else(|| {
                ApiError::bad(format!("`{key}` must be a boolean"))
            })?)))
        }
    }
}

fn package_bool(
    body: &serde_json::Map<String, Value>,
    key: &str,
    default: bool,
) -> Result<bool, ApiError> {
    match body.get(key) {
        Some(value) => value
            .as_bool()
            .ok_or_else(|| ApiError::bad(format!("`{key}` must be a boolean"))),
        None => Ok(default),
    }
}

fn package_text(
    body: &serde_json::Map<String, Value>,
    key: &str,
    default: &str,
) -> Result<String, ApiError> {
    match body.get(key) {
        Some(value) => Ok(field_str_value(value, key)?.to_string()),
        None => Ok(default.to_string()),
    }
}

impl App {
    pub(super) fn list_packages(
        &mut self,
        request: &super::Request,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        self.require_root(&auth)?;
        let packages = control::list_packages(&self.store).map_err(map_control)?;
        Ok(super::Response::json(
            200,
            json!(packages.iter().map(present::package).collect::<Vec<_>>()),
        ))
    }

    pub(super) fn add_package(
        &mut self,
        request: &super::Request,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        self.require_root(&auth)?;
        require_csrf(&auth, request)?;
        let body = object(request)?;
        only(
            &body,
            &[
                "name",
                "quota_mb",
                "quota_inodes",
                "bandwidth_mb",
                "cpu_quota_percent",
                "memory_limit_mb",
                "io_weight",
                "max_processes",
                "bandwidth_rate_kbps",
                "max_domains",
                "max_databases",
                "max_ssh_keys",
                "max_cron_jobs",
                "sftp_enabled",
                "webdav_enabled",
                "ssh_shell_enabled",
                "php_enabled",
                "php_mode",
                "max_apps",
                "cron_enabled",
                "default_php",
            ],
        )?;
        let fields = package_fields(&body, None)?;
        let package = control::add_package(
            &mut self.store,
            &self.config,
            &fields,
            Some(auth.user.id),
            now(),
        )
        .map_err(map_control)?;
        Ok(super::Response::json(201, present::package(&package)))
    }

    pub(super) fn get_package(
        &mut self,
        request: &super::Request,
        id: &str,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        self.require_root(&auth)?;
        let id = parse_package_id(id)?;
        let package = self
            .store
            .package_by_id(id)
            .map_err(super::map_store)?
            .ok_or_else(ApiError::not_found)?;
        Ok(super::Response::json(200, present::package(&package)))
    }

    pub(super) fn update_package(
        &mut self,
        request: &super::Request,
        id: &str,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        self.require_root(&auth)?;
        require_csrf(&auth, request)?;
        let id = parse_package_id(id)?;
        let existing = self
            .store
            .package_by_id(id)
            .map_err(super::map_store)?
            .ok_or_else(ApiError::not_found)?;
        let body = object(request)?;
        only(
            &body,
            &[
                "name",
                "quota_mb",
                "quota_inodes",
                "bandwidth_mb",
                "cpu_quota_percent",
                "memory_limit_mb",
                "io_weight",
                "max_processes",
                "bandwidth_rate_kbps",
                "max_domains",
                "max_databases",
                "max_ssh_keys",
                "max_cron_jobs",
                "sftp_enabled",
                "webdav_enabled",
                "ssh_shell_enabled",
                "php_enabled",
                "php_mode",
                "max_apps",
                "cron_enabled",
                "default_php",
            ],
        )?;
        let fields = package_fields(&body, Some(&existing))?;
        let package = control::update_package(
            &mut self.store,
            &self.config,
            id,
            &fields,
            Some(auth.user.id),
            now(),
        )
        .map_err(map_control)?;
        Ok(super::Response::json(200, present::package(&package)))
    }

    pub(super) fn remove_package(
        &mut self,
        request: &super::Request,
        id: &str,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        self.require_root(&auth)?;
        require_csrf(&auth, request)?;
        let id = parse_package_id(id)?;
        control::remove_package(&mut self.store, id, Some(auth.user.id), now())
            .map_err(map_control)?;
        Ok(super::Response::json(
            200,
            json!({ "id": id, "removed": true }),
        ))
    }

    pub(super) fn set_user_package(
        &mut self,
        request: &super::Request,
        id: &str,
    ) -> Result<super::Response, ApiError> {
        let id = super::parse_user_id(id)?;
        let auth = self.authenticate(request)?;
        self.require_root(&auth)?;
        require_csrf(&auth, request)?;
        self.user_target(&auth, id)?;
        let body = object(request)?;
        only(&body, &["package_id"])?;
        let Some(value) = body.get("package_id") else {
            return Err(ApiError::bad("missing `package_id`"));
        };
        let package_id = match value {
            Value::Null => None,
            value => {
                let value = field_u64_value(value, "package_id")?;
                Some(i64::try_from(value).map_err(|_| ApiError::bad("`package_id` is too large"))?)
            }
        };
        let user = control::set_user_package(
            &mut self.store,
            &self.config,
            id,
            package_id,
            Some(auth.user.id),
            now(),
        )
        .map_err(map_control)?;
        Ok(super::Response::json(200, present::user(&user)))
    }

    pub(super) fn get_user_limits(
        &mut self,
        request: &super::Request,
        id: &str,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        let id = super::parse_user_id(id)?;
        let user = self.user_target(&auth, id)?;
        let view = control::user_limits(&self.store, user.id).map_err(map_control)?;
        Ok(super::Response::json(200, present::user_limits(&view)))
    }

    pub(super) fn update_user_limits(
        &mut self,
        request: &super::Request,
        id: &str,
    ) -> Result<super::Response, ApiError> {
        let id = super::parse_user_id(id)?;
        let auth = self.authenticate(request)?;
        self.require_root(&auth)?;
        require_csrf(&auth, request)?;
        self.user_target(&auth, id)?;
        let body = object(request)?;
        only(
            &body,
            &[
                "quota_mb",
                "quota_inodes",
                "bandwidth_mb",
                "cpu_quota_percent",
                "memory_limit_mb",
                "io_weight",
                "max_processes",
                "bandwidth_rate_kbps",
                "max_domains",
                "max_databases",
                "max_ssh_keys",
                "max_cron_jobs",
                "php",
                "sftp_enabled",
                "webdav_enabled",
                "ssh_shell_enabled",
                "php_enabled",
                "php_mode",
                "max_apps",
                "cron_enabled",
                "clear",
            ],
        )?;
        if body.is_empty() {
            return Err(ApiError::bad(
                "provide at least one override field or `clear`",
            ));
        }
        let clear_all = match body.get("clear") {
            Some(value) => value
                .as_bool()
                .ok_or_else(|| ApiError::bad("`clear` must be a boolean"))?,
            None => false,
        };
        let php = match body.get("php") {
            None => None,
            Some(Value::Null) => Some(None),
            Some(value) => Some(Some(field_str_value(value, "php")?.to_string())),
        };
        let php_mode = match body.get("php_mode") {
            None => None,
            Some(Value::Null) => Some(None),
            Some(value) => Some(Some(field_str_value(value, "php_mode")?.to_string())),
        };
        let patch = control::OverridePatch {
            quota_mb: optional_override_u64(&body, "quota_mb")?,
            quota_inodes: optional_override_u64(&body, "quota_inodes")?,
            bandwidth_mb: optional_override_u64(&body, "bandwidth_mb")?,
            cpu_quota_percent: optional_override_u32(&body, "cpu_quota_percent")?,
            memory_limit_mb: optional_override_u64(&body, "memory_limit_mb")?,
            io_weight: optional_override_u32(&body, "io_weight")?,
            max_processes: optional_override_u32(&body, "max_processes")?,
            bandwidth_rate_kbps: optional_override_u32(&body, "bandwidth_rate_kbps")?,
            max_domains: optional_override_u32(&body, "max_domains")?,
            max_databases: optional_override_u32(&body, "max_databases")?,
            max_ssh_keys: optional_override_u32(&body, "max_ssh_keys")?,
            max_cron_jobs: optional_override_u32(&body, "max_cron_jobs")?,
            php,
            sftp_enabled: optional_override_bool(&body, "sftp_enabled")?,
            webdav_enabled: optional_override_bool(&body, "webdav_enabled")?,
            ssh_shell_enabled: optional_override_bool(&body, "ssh_shell_enabled")?,
            php_enabled: optional_override_bool(&body, "php_enabled")?,
            php_mode,
            max_apps: optional_override_u32(&body, "max_apps")?,
            cron_enabled: optional_override_bool(&body, "cron_enabled")?,
        };
        control::update_user_overrides(
            &mut self.store,
            &self.config,
            id,
            &patch,
            clear_all,
            Some(auth.user.id),
            now(),
        )
        .map_err(map_control)?;
        let view = control::user_limits(&self.store, id).map_err(map_control)?;
        Ok(super::Response::json(200, present::user_limits(&view)))
    }
}

fn parse_package_id(value: &str) -> Result<i64, ApiError> {
    let id = value.parse::<i64>().map_err(|_| ApiError::not_found())?;
    if id <= 0 {
        return Err(ApiError::not_found());
    }
    Ok(id)
}
