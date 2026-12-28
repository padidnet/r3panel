//! Login throttle and operational metrics endpoints.

use super::{now, ApiError, App};
use crate::{present, system};

impl App {
    pub(super) fn metrics(
        &mut self,
        request: &super::Request,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        self.require_root(&auth)?;
        let at = now();
        let snapshot = system::throttle_snapshot(&self.store, at).map_err(super::map_system)?;
        let operational = system::operational_metrics(&self.store, &self.config, at)
            .map_err(super::map_system)?;
        Ok(super::Response::json(
            200,
            present::metrics(&snapshot, &operational, &self.api_metrics),
        ))
    }

    pub(super) fn metrics_prometheus(&self) -> Result<super::Response, ApiError> {
        let at = now();
        let snapshot = system::throttle_snapshot(&self.store, at).map_err(super::map_system)?;
        let operational = system::operational_metrics(&self.store, &self.config, at)
            .map_err(super::map_system)?;
        Ok(super::Response::prometheus(system::render_prometheus(
            &snapshot,
            &operational,
            &self.api_metrics,
        )))
    }
}
