//! Nginx `auth_request` endpoints for the user Adminer and file routes.

use super::{ApiError, App};

impl App {
    pub(super) fn adminer_authorize(
        &mut self,
        request: &super::Request,
    ) -> Result<super::Response, ApiError> {
        self.authorize_uri_tenant(request, "adminer")
    }

    /// Validate the session or Basic credentials and the user in
    /// `X-Original-URI` (`/<prefix>/<user-id>/...`).
    pub(super) fn authorize_uri_tenant(
        &mut self,
        request: &super::Request,
        prefix: &str,
    ) -> Result<super::Response, ApiError> {
        let original = request
            .header("x-original-uri")
            .ok_or_else(|| ApiError::bad("missing original URI"))?;
        let user_id = route_user(original, prefix)?;
        let user = self.authorize_request_user(request)?;
        self.authorize_target_user(&user, user_id)?;
        Ok(super::Response {
            status: 204,
            body: String::new(),
            content_type: None,
            set_cookie: None,
            www_authenticate: None,
        })
    }
}

fn route_user(uri: &str, prefix: &str) -> Result<i64, ApiError> {
    let path = uri.split('?').next().unwrap_or("");
    let mut segments = path.split('/').filter(|segment| !segment.is_empty());
    if segments.next() != Some(prefix) {
        return Err(ApiError::not_found());
    }
    let id = segments.next().ok_or_else(ApiError::not_found)?;
    super::parse_user_id(id)
}
