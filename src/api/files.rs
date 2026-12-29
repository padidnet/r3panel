//! Tenant file-access authorization (`auth_request` for Dufs/WebDAV).
//!
//! The route accepts either a panel session cookie or HTTP Basic credentials
//! from a WebDAV client. Both authenticate against the panel user table and
//! pass the same tenant-assignment check.

use serde_json::{json, Value};

use super::{
    field_str, field_str_value, map_control, now, object, only, require_csrf, ApiError, App,
};
use crate::control;

impl App {
    pub(super) fn files_authorize(
        &mut self,
        request: &super::Request,
    ) -> Result<super::Response, ApiError> {
        self.authorize_uri_tenant(request, "files")?;
        self.require_feature_for_uri(request, "files", "webdav_enabled")?;
        Ok(super::Response {
            status: 204,
            body: String::new(),
            content_type: None,
            set_cookie: None,
            www_authenticate: None,
        })
    }

    pub(super) fn request_file_operation(
        &mut self,
        request: &super::Request,
        id: &str,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        require_csrf(&auth, request)?;
        let id = super::parse_user_id(id)?;
        self.authorize_user_access(&auth, id)?;
        let body = object(request)?;
        only(&body, &["kind", "path", "mode"])?;
        let kind = field_str(&body, "kind")?;
        let path = field_str(&body, "path")?;
        let mode = match body.get("mode") {
            None | Some(Value::Null) => None,
            Some(value) => Some(field_str_value(value, "mode")?),
        };
        let outcome = control::request_file_operation(
            &mut self.store,
            &self.config,
            id,
            kind,
            path,
            mode,
            Some(auth.user.id),
            3000,
            now(),
        )
        .map_err(map_control)?;
        Ok(super::Response::json(
            202,
            json!({
                "id": outcome.id,
                "status": outcome.status,
                "message": outcome.message,
            }),
        ))
    }
}
