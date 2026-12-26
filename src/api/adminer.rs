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
    /// `X-Original-URI` (`/<prefix>/<username>/...`).
    pub(super) fn authorize_uri_tenant(
        &mut self,
        request: &super::Request,
        prefix: &str,
    ) -> Result<super::Response, ApiError> {
        let original = request
            .header("x-original-uri")
            .ok_or_else(|| ApiError::bad("missing original URI"))?;
        let username = route_user(original, prefix)?;
        let user = self.authorize_request_user(request, Some(&username))?;
        let target = self
            .store
            .user_by_login(&username)
            .map_err(super::map_store)?
            .ok_or_else(ApiError::not_found)?;
        self.authorize_target_user(&user, target.id)?;
        Ok(super::Response {
            status: 204,
            body: String::new(),
            content_type: None,
            set_cookie: None,
            www_authenticate: None,
        })
    }
}

fn route_user(uri: &str, prefix: &str) -> Result<String, ApiError> {
    let path = uri.split('?').next().unwrap_or("");
    let mut segments = path.split('/').filter(|segment| !segment.is_empty());
    if segments.next() != Some(prefix) {
        return Err(ApiError::not_found());
    }
    let username = segments.next().ok_or_else(ApiError::not_found)?;
    crate::hosting::validate_username(username).map_err(|_| ApiError::not_found())
}
