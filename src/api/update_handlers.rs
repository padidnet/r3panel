//! Root-only r3panel version, update check and background update job endpoints.

use serde_json::Value;

use super::{field_str, map_control, now, object, only, require_csrf, ApiError, App};
use crate::{control, present, system};

impl App {
    pub(super) fn update_status(
        &mut self,
        request: &super::Request,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        self.require_root(&auth)?;
        let status = system::update_status(&self.store).map_err(super::map_system)?;
        Ok(super::Response::json(200, present::update_status(&status)))
    }

    pub(super) fn check_update(
        &mut self,
        request: &super::Request,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        self.require_root(&auth)?;
        require_csrf(&auth, request)?;
        let check = control::request_update_check(
            &mut self.store,
            &self.config,
            Some(auth.user.id),
            now(),
        )
        .map_err(map_control)?;
        Ok(super::Response::json(202, present::update_check(&check)))
    }

    pub(super) fn request_update(
        &mut self,
        request: &super::Request,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        self.require_root(&auth)?;
        require_csrf(&auth, request)?;
        let body = object(request)?;
        only(&body, &["target_version", "confirm"])?;
        let target_version = field_str(&body, "target_version")?;
        if body.get("confirm").and_then(Value::as_bool) != Some(true) {
            return Err(ApiError::bad("update requires `confirm: true`"));
        }
        let job = control::request_update(
            &mut self.store,
            &self.config,
            target_version,
            Some(auth.user.id),
            now(),
        )
        .map_err(map_control)?;
        Ok(super::Response::json(202, present::update_job(&job)))
    }
}
