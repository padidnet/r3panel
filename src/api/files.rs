//! Tenant file-access authorization (`auth_request` for Dufs/WebDAV).
//!
//! The route accepts either a panel session cookie or HTTP Basic credentials
//! from a WebDAV client. Both authenticate against the panel user table and
//! pass the same tenant-assignment check.

use super::{ApiError, App};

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
}
