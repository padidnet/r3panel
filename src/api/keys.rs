//! Tenant SSH key management.

use serde_json::json;

use super::{map_control, now, object, only, require_csrf, ApiError, App};
use crate::{control, present};

impl App {
    pub(super) fn list_tenant_keys(
        &mut self,
        request: &super::Request,
        id: &str,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        let tenant = self.tenant(&auth, super::parse_tenant_id(id)?)?;
        let keys = self
            .store
            .tenant_keys(tenant.id)
            .map_err(super::map_store)?;
        Ok(super::Response::json(
            200,
            json!(keys.iter().map(present::tenant_key).collect::<Vec<_>>()),
        ))
    }

    pub(super) fn add_tenant_key(
        &mut self,
        request: &super::Request,
        id: &str,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        require_csrf(&auth, request)?;
        let id = super::parse_tenant_id(id)?;
        self.tenant(&auth, id)?;
        let body = object(request)?;
        only(&body, &["name", "public_key"])?;
        let name = super::field_str(&body, "name")?;
        let public_key = super::field_str(&body, "public_key")?;
        let key = control::add_tenant_key(
            &mut self.store,
            &self.config,
            id,
            name,
            public_key,
            Some(auth.user.id),
            now(),
        )
        .map_err(map_control)?;
        Ok(super::Response::json(201, present::tenant_key(&key)))
    }

    pub(super) fn remove_tenant_key(
        &mut self,
        request: &super::Request,
        id: &str,
        key_id: &str,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        require_csrf(&auth, request)?;
        let id = super::parse_tenant_id(id)?;
        self.tenant(&auth, id)?;
        let key_id = key_id
            .parse::<i64>()
            .ok()
            .filter(|value| *value > 0)
            .ok_or_else(ApiError::not_found)?;
        control::remove_tenant_key(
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
}
