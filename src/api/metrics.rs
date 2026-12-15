//! Login throttle counters shared by JSON and Prometheus endpoints.

use super::{now, ApiError, App};
use crate::{present, system};

impl App {
    pub(super) fn metrics(
        &mut self,
        request: &super::Request,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        self.require_root(&auth)?;
        let snapshot = system::throttle_snapshot(&self.store, now()).map_err(super::map_system)?;
        Ok(super::Response::json(
            200,
            present::throttle_metrics(&snapshot),
        ))
    }

    pub(super) fn metrics_prometheus(&self) -> Result<super::Response, ApiError> {
        let snapshot = system::throttle_snapshot(&self.store, now()).map_err(super::map_system)?;
        Ok(super::Response::prometheus(system::render_prometheus(
            &snapshot,
        )))
    }
}
