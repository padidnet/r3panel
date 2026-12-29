//! Root PHP runtime inventory and FPM reload endpoints.

use serde_json::json;

use super::{map_control, now, require_csrf, ApiError, App};
use crate::{control, php_runtime};

impl App {
    pub(super) fn php_runtime(
        &mut self,
        request: &super::Request,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        self.require_root(&auth)?;
        let runtime =
            php_runtime::runtime(&self.store, &self.config, now()).map_err(super::map_store)?;
        Ok(super::Response::json(
            200,
            php_runtime::runtime_json(&runtime),
        ))
    }

    pub(super) fn php_reload(
        &mut self,
        request: &super::Request,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        self.require_root(&auth)?;
        require_csrf(&auth, request)?;
        let outcome = control::request_php_reload(
            &mut self.store,
            &self.config,
            Some(auth.user.id),
            3000,
            now(),
        )
        .map_err(map_control)?;
        Ok(super::Response::json(
            202,
            json!({"status": outcome.status, "message": outcome.message}),
        ))
    }
}
