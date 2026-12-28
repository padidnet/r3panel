//! TOTP self-service enrollment and login-factor management endpoints.

use serde_json::json;

use super::{field_str, map_control, now, object, only, require_csrf, ApiError, App};
use crate::{control, present};

impl App {
    pub(super) fn get_totp_status(
        &mut self,
        request: &super::Request,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        let status = control::totp_status(&self.store, auth.user.id).map_err(map_control)?;
        Ok(super::Response::json(200, present::totp_status(&status)))
    }

    pub(super) fn setup_totp(
        &mut self,
        request: &super::Request,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        require_csrf(&auth, request)?;
        let body = object(request)?;
        only(&body, &[])?;
        let setup = control::setup_totp(
            &mut self.store,
            &self.config,
            auth.user.id,
            Some(auth.user.id),
            now(),
        )
        .map_err(map_control)?;
        Ok(super::Response::json(200, present::totp_setup(&setup)))
    }

    pub(super) fn enable_totp(
        &mut self,
        request: &super::Request,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        require_csrf(&auth, request)?;
        let body = object(request)?;
        only(&body, &["code"])?;
        let code = field_str(&body, "code")?;
        let codes = control::enable_totp(
            &mut self.store,
            &self.config,
            auth.user.id,
            code,
            Some(auth.user.id),
            now(),
        )
        .map_err(map_control)?;
        Ok(super::Response::json(
            200,
            json!({ "recovery_codes": codes }),
        ))
    }

    pub(super) fn disable_totp(
        &mut self,
        request: &super::Request,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        require_csrf(&auth, request)?;
        let body = object(request)?;
        only(&body, &["password", "code"])?;
        let password = field_str(&body, "password")?;
        let code = field_str(&body, "code")?;
        control::disable_totp(
            &mut self.store,
            &self.config,
            auth.user.id,
            password,
            code,
            Some(auth.user.id),
            now(),
        )
        .map_err(map_control)?;
        self.store
            .delete_other_sessions(auth.user.id, &auth.token_hash)
            .map_err(ApiError::internal)?;
        Ok(super::Response::json(200, json!({ "ok": true })))
    }
}
