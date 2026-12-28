//! Per-user bandwidth usage endpoint.

use super::{now, ApiError, App};
use crate::{present, system};

impl App {
    pub(super) fn get_user_usage(
        &mut self,
        request: &super::Request,
        id: &str,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        let id = super::parse_user_id(id)?;
        let user = self.user_target(&auth, id)?;
        let view = system::user_usage(&self.store, user.id).map_err(super::map_system)?;
        Ok(super::Response::json(200, present::user_usage(&view)))
    }

    pub(super) fn get_user_bandwidth(
        &mut self,
        request: &super::Request,
        id: &str,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        let id = super::parse_user_id(id)?;
        let user = self.user_target(&auth, id)?;
        let view =
            system::user_bandwidth(&self.store, user.id, now()).map_err(super::map_system)?;
        Ok(super::Response::json(200, present::bandwidth(&view)))
    }
}
