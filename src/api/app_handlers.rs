//! App, domain sub-path route and PHP baseline endpoints.

use serde_json::{json, Value};

use super::{
    field_str, field_str_value, field_u64_value, map_control, now, object, only, require_csrf,
    ApiError, App,
};
use crate::{control, php, present, store};

fn parse_positive_id(value: &str) -> Result<i64, ApiError> {
    value
        .parse::<i64>()
        .ok()
        .filter(|id| *id > 0)
        .ok_or_else(ApiError::not_found)
}

fn optional_u16(
    body: &serde_json::Map<String, Value>,
    name: &str,
) -> Result<Option<Option<u16>>, ApiError> {
    match body.get(name) {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(None)),
        Some(value) => {
            let value = field_u64_value(value, name)?;
            let port = u16::try_from(value)
                .map_err(|_| ApiError::bad(format!("`{name}` is out of range")))?;
            Ok(Some(Some(port)))
        }
    }
}

fn app_fields_from_object(
    body: &serde_json::Map<String, Value>,
    existing: Option<&store::App>,
) -> Result<store::AppFields, ApiError> {
    let name = match body.get("name") {
        Some(value) => field_str_value(value, "name")?.to_string(),
        None => existing
            .map(|app| app.name.clone())
            .ok_or_else(|| ApiError::bad("missing `name`"))?,
    };
    let runtime = match body.get("runtime") {
        Some(value) => field_str_value(value, "runtime")?.to_string(),
        None => existing
            .map(|app| app.runtime.clone())
            .ok_or_else(|| ApiError::bad("missing `runtime`"))?,
    };
    let working_dir = match body.get("working_dir") {
        Some(value) => field_str_value(value, "working_dir")?.to_string(),
        None => existing.map_or_else(|| ".".to_string(), |app| app.working_dir.clone()),
    };
    let command = match body.get("command") {
        Some(value) => field_str_value(value, "command")?.to_string(),
        None => existing
            .map(|app| app.command.clone())
            .ok_or_else(|| ApiError::bad("missing `command`"))?,
    };
    let env_json = match body.get("env_json") {
        Some(value) => field_str_value(value, "env_json")?.to_string(),
        None => existing.map_or_else(|| "{}".to_string(), |app| app.env_json.clone()),
    };
    let port = match body.get("port") {
        None => existing.and_then(|app| app.port),
        Some(Value::Null) => None,
        Some(value) => {
            let value = field_u64_value(value, "port")?;
            Some(u16::try_from(value).map_err(|_| ApiError::bad("`port` is out of range"))?)
        }
    };
    let autostart = match body.get("autostart") {
        Some(value) => value
            .as_bool()
            .ok_or_else(|| ApiError::bad("`autostart` must be a boolean"))?,
        None => existing.is_none_or(|app| app.autostart),
    };
    let enabled = match body.get("enabled") {
        Some(value) => value
            .as_bool()
            .ok_or_else(|| ApiError::bad("`enabled` must be a boolean"))?,
        None => existing.is_none_or(|app| app.enabled),
    };
    Ok(store::AppFields {
        name,
        runtime,
        working_dir,
        command,
        env_json,
        port,
        autostart,
        enabled,
    })
}

impl App {
    pub(super) fn php_versions(&mut self) -> Result<super::Response, ApiError> {
        let infos = php::version_infos(&self.config);
        Ok(super::Response::json(
            200,
            json!(infos.iter().map(present::php_version).collect::<Vec<_>>()),
        ))
    }

    pub(super) fn list_user_apps(
        &mut self,
        request: &super::Request,
        id: &str,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        let user = self.user_target(&auth, super::parse_user_id(id)?)?;
        let apps = self.store.user_apps(user.id).map_err(super::map_store)?;
        Ok(super::Response::json(
            200,
            json!(apps.iter().map(present::app).collect::<Vec<_>>()),
        ))
    }

    pub(super) fn get_user_app(
        &mut self,
        request: &super::Request,
        id: &str,
        app_id: &str,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        let user = self.user_target(&auth, super::parse_user_id(id)?)?;
        let app_id = parse_positive_id(app_id)?;
        let app = self
            .store
            .app_by_id(app_id)
            .map_err(super::map_store)?
            .filter(|app| app.user_id == user.id)
            .ok_or_else(ApiError::not_found)?;
        Ok(super::Response::json(200, present::app(&app)))
    }

    pub(super) fn create_user_app(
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
                "name",
                "runtime",
                "working_dir",
                "command",
                "env_json",
                "port",
                "autostart",
                "enabled",
            ],
        )?;
        let fields = app_fields_from_object(&body, None)?;
        let app = control::add_app(
            &mut self.store,
            &self.config,
            id,
            &fields,
            Some(auth.user.id),
            now(),
        )
        .map_err(map_control)?;
        Ok(super::Response::json(201, present::app(&app)))
    }

    pub(super) fn update_user_app(
        &mut self,
        request: &super::Request,
        id: &str,
        app_id: &str,
    ) -> Result<super::Response, ApiError> {
        let id = super::parse_user_id(id)?;
        let auth = self.authorize_own_or_root(request, id)?;
        require_csrf(&auth, request)?;
        self.user_target(&auth, id)?;
        let app_id = parse_positive_id(app_id)?;
        let body = object(request)?;
        only(
            &body,
            &[
                "name",
                "runtime",
                "working_dir",
                "command",
                "env_json",
                "port",
                "autostart",
                "enabled",
            ],
        )?;
        if body.is_empty() {
            return Err(ApiError::bad("provide at least one app field to update"));
        }
        let existing = self
            .store
            .app_by_id(app_id)
            .map_err(super::map_store)?
            .filter(|app| app.user_id == id)
            .ok_or_else(ApiError::not_found)?;
        let fields = app_fields_from_object(&body, Some(&existing))?;
        let app = control::update_app(
            &mut self.store,
            &self.config,
            id,
            app_id,
            &fields,
            Some(auth.user.id),
            now(),
        )
        .map_err(map_control)?;
        Ok(super::Response::json(200, present::app(&app)))
    }

    pub(super) fn delete_user_app(
        &mut self,
        request: &super::Request,
        id: &str,
        app_id: &str,
    ) -> Result<super::Response, ApiError> {
        let id = super::parse_user_id(id)?;
        let auth = self.authorize_own_or_root(request, id)?;
        require_csrf(&auth, request)?;
        self.user_target(&auth, id)?;
        let app_id = parse_positive_id(app_id)?;
        control::delete_app(
            &mut self.store,
            &self.config,
            id,
            app_id,
            Some(auth.user.id),
            now(),
        )
        .map_err(map_control)?;
        Ok(super::Response::json(
            200,
            json!({ "id": app_id, "removed": true }),
        ))
    }

    pub(super) fn user_app_action(
        &mut self,
        request: &super::Request,
        id: &str,
        app_id: &str,
    ) -> Result<super::Response, ApiError> {
        let id = super::parse_user_id(id)?;
        let auth = self.authorize_own_or_root(request, id)?;
        require_csrf(&auth, request)?;
        self.user_target(&auth, id)?;
        let app_id = parse_positive_id(app_id)?;
        let body = object(request)?;
        only(&body, &["action"])?;
        let action = field_str(&body, "action")?;
        let app = control::app_action(
            &mut self.store,
            &self.config,
            id,
            app_id,
            action,
            Some(auth.user.id),
            now(),
        )
        .map_err(map_control)?;
        Ok(super::Response::json(200, present::app(&app)))
    }

    pub(super) fn get_user_app_logs(
        &mut self,
        request: &super::Request,
        id: &str,
        app_id: &str,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        let user = self.user_target(&auth, super::parse_user_id(id)?)?;
        let app_id = parse_positive_id(app_id)?;
        let app = self
            .store
            .app_by_id(app_id)
            .map_err(super::map_store)?
            .filter(|app| app.user_id == user.id)
            .ok_or_else(ApiError::not_found)?;
        let (path, lines) = control::app_log_lines(&self.store, &self.config, &user, &app, 200)
            .map_err(map_control)?;
        Ok(super::Response::json(200, present::app_logs(&path, &lines)))
    }

    pub(super) fn get_user_app_diagnostics(
        &mut self,
        request: &super::Request,
        id: &str,
        app_id: &str,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        let user = self.user_target(&auth, super::parse_user_id(id)?)?;
        let app_id = parse_positive_id(app_id)?;
        let app = self
            .store
            .app_by_id(app_id)
            .map_err(super::map_store)?
            .filter(|app| app.user_id == user.id)
            .ok_or_else(ApiError::not_found)?;
        let view = control::app_diagnostics(&self.store, &self.config, &user, &app)
            .map_err(map_control)?;
        Ok(super::Response::json(200, present::app_diagnostics(&view)))
    }

    pub(super) fn list_user_domain_routes(
        &mut self,
        request: &super::Request,
        id: &str,
        host: &str,
    ) -> Result<super::Response, ApiError> {
        let id = super::parse_user_id(id)?;
        let auth = self.authorize_own_or_root(request, id)?;
        let domain = self.owned_domain(&auth, id, host)?;
        let routes = self
            .store
            .domain_path_routes(Some(&domain.host))
            .map_err(super::map_store)?;
        Ok(super::Response::json(
            200,
            json!(routes.iter().map(present::domain_route).collect::<Vec<_>>()),
        ))
    }

    pub(super) fn add_user_domain_route(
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
                "path_prefix",
                "target_kind",
                "app_id",
                "target_port",
                "web_path",
            ],
        )?;
        let path_prefix = field_str(&body, "path_prefix")?.to_string();
        let target_kind = field_str(&body, "target_kind")?.to_string();
        let app_id = match body.get("app_id") {
            None | Some(Value::Null) => None,
            Some(value) => {
                let value = field_u64_value(value, "app_id")?;
                Some(i64::try_from(value).map_err(|_| ApiError::bad("`app_id` is too large"))?)
            }
        };
        let target_port = optional_u16(&body, "target_port")?.flatten();
        let web_path = match body.get("web_path") {
            None | Some(Value::Null) => None,
            Some(value) => Some(field_str_value(value, "web_path")?.to_string()),
        };
        let route = control::add_domain_route(
            &mut self.store,
            &self.config,
            id,
            &domain.host,
            &control::DomainRouteOptions {
                path_prefix,
                target_kind,
                app_id,
                target_port,
                web_path,
            },
            Some(auth.user.id),
            now(),
        )
        .map_err(map_control)?;
        Ok(super::Response::json(201, present::domain_route(&route)))
    }

    pub(super) fn delete_user_domain_route(
        &mut self,
        request: &super::Request,
        id: &str,
        host: &str,
        route_id: &str,
    ) -> Result<super::Response, ApiError> {
        let id = super::parse_user_id(id)?;
        let auth = self.authorize_own_or_root(request, id)?;
        require_csrf(&auth, request)?;
        let domain = self.owned_domain(&auth, id, host)?;
        let route_id = parse_positive_id(route_id)?;
        control::delete_domain_route(
            &mut self.store,
            &self.config,
            id,
            &domain.host,
            route_id,
            Some(auth.user.id),
            now(),
        )
        .map_err(map_control)?;
        Ok(super::Response::json(
            200,
            json!({ "id": route_id, "removed": true }),
        ))
    }
}
