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
        self.authorize_uri_tenant(request, "files")
    }
}
