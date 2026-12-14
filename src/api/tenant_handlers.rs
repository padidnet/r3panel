//! Tenant endpoints.

use serde_json::{json, Value};

use super::{
    field_str, field_str_value, field_u64_value, idempotency_key, map_control, now, object, only,
    require_csrf, ApiError, App,
};
use crate::{control, present, store};

impl App {
    pub(super) fn list_tenants(
        &mut self,
        request: &super::Request,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        let tenants = self.visible_tenants(&auth)?;
        Ok(super::Response::json(
            200,
            json!(tenants.iter().map(present::tenant).collect::<Vec<_>>()),
        ))
    }

    pub(super) fn get_tenant(
        &mut self,
        request: &super::Request,
        id: &str,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        let tenant = self.tenant(&auth, super::parse_tenant_id(id)?)?;
        Ok(super::Response::json(200, present::tenant(&tenant)))
    }

    pub(super) fn create_tenant(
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
        only(&body, &["username", "php", "quota_mb"])?;
        self.store
            .prune_idempotency(now() - super::IDEMPOTENCY_RETENTION)
            .map_err(ApiError::internal)?;
        let username = field_str(&body, "username")?.to_string();
        let php = match body.get("php") {
            Some(value) => field_str_value(value, "php")?.to_string(),
            None => "8.2".to_string(),
        };
        let quota_mb = match body.get("quota_mb") {
            Some(value) => field_u64_value(value, "quota_mb")?,
            None => 0,
        };

        let created_at = now();
        let tenant = control::create_tenant(
            &mut self.store,
            &self.config,
            &store::NewTenant {
                username,
                php,
                quota_mb,
            },
            Some(auth.user.id),
            created_at,
        )
        .map_err(map_control)?;
        let response = super::Response::json(201, present::tenant(&tenant));
        self.store
            .remember_idempotent(auth.user.id, key, created_at, 201, &response.body)
            .map_err(ApiError::internal)?;
        Ok(response)
    }

    pub(super) fn rename_tenant(
        &mut self,
        request: &super::Request,
        id: &str,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        self.require_root(&auth)?;
        require_csrf(&auth, request)?;
        let id = super::parse_tenant_id(id)?;
        let body = object(request)?;
        only(&body, &["username"])?;
        let username = field_str(&body, "username")?;
        let tenant =
            control::rename_tenant(&mut self.store, id, username, Some(auth.user.id), now())
                .map_err(map_control)?;
        Ok(super::Response::json(200, present::tenant(&tenant)))
    }

    pub(super) fn tenant_action(
        &mut self,
        request: &super::Request,
        id: &str,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        require_csrf(&auth, request)?;
        let id = super::parse_tenant_id(id)?;
        let body = object(request)?;
        only(&body, &["action", "confirm"])?;
        let action = match field_str(&body, "action")? {
            "start" => control::TenantAction::Start,
            "stop" => control::TenantAction::Stop,
            "delete" => {
                self.require_root(&auth)?;
                if body.get("confirm").and_then(Value::as_bool) != Some(true) {
                    return Err(ApiError::bad("delete requires `confirm: true`"));
                }
                control::TenantAction::Delete
            }
            _ => return Err(ApiError::bad("action must be start, stop or delete")),
        };
        self.tenant(&auth, id)?;
        let tenant = control::tenant_action(
            &mut self.store,
            &self.config,
            id,
            action,
            Some(auth.user.id),
            now(),
        )
        .map_err(map_control)?;
        Ok(super::Response::json(200, present::tenant(&tenant)))
    }
}
