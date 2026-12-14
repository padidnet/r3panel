//! Root-only, aggregate login-throttle counters.

use serde_json::{json, Value};

use super::{now, ApiError, App};
use crate::accounts::ThrottleCounters;

impl App {
    pub(super) fn metrics(
        &mut self,
        request: &super::Request,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        self.require_root(&auth)?;
        let cutoff = now() - super::LOGIN_WINDOW;
        let users = self
            .store
            .user_throttle_metrics(cutoff, super::LOGIN_ATTEMPTS)
            .map_err(ApiError::internal)?;
        let ips = self
            .store
            .ip_throttle_metrics(cutoff, super::LOGIN_IP_ATTEMPTS)
            .map_err(ApiError::internal)?;
        Ok(super::Response::json(
            200,
            json!({
                "window_seconds": super::LOGIN_WINDOW,
                "username": counters(users, super::LOGIN_ATTEMPTS),
                "ip": counters(ips, super::LOGIN_IP_ATTEMPTS),
            }),
        ))
    }
}

fn counters(value: ThrottleCounters, limit: u32) -> Value {
    json!({
        "limit": limit,
        "tracked": value.tracked,
        "blocked": value.blocked,
        "failures": value.failures,
    })
}
