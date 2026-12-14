//! Nginx `auth_request` endpoint for the tenant Adminer route.

use super::{ApiError, App};

impl App {
    pub(super) fn adminer_authorize(
        &mut self,
        request: &super::Request,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        let original = request
            .header("x-original-uri")
            .ok_or_else(|| ApiError::bad("missing original URI"))?;
        let tenant_id = adminer_tenant(original)?;
        self.authorize_tenant(&auth, tenant_id)?;
        Ok(super::Response {
            status: 204,
            body: String::new(),
            content_type: None,
            set_cookie: None,
        })
    }
}

fn adminer_tenant(uri: &str) -> Result<i64, ApiError> {
    let path = uri.split('?').next().unwrap_or("");
    let mut segments = path.split('/').filter(|segment| !segment.is_empty());
    if segments.next() != Some("adminer") {
        return Err(ApiError::not_found());
    }
    let id = segments.next().ok_or_else(ApiError::not_found)?;
    super::parse_tenant_id(id)
}
