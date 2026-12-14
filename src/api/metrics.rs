//! Throttle counters: root-only JSON and aggregate Prometheus text.

use serde_json::{json, Value};

use super::{now, ApiError, App};
use crate::accounts::ThrottleCounters;

struct Snapshot {
    window: i64,
    users: ThrottleCounters,
    users_limit: u32,
    ips: ThrottleCounters,
    ips_limit: u32,
}

impl App {
    pub(super) fn metrics(
        &mut self,
        request: &super::Request,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        self.require_root(&auth)?;
        let snapshot = self.throttle_snapshot()?;
        Ok(super::Response::json(
            200,
            json!({
                "window_seconds": snapshot.window,
                "username": counters(snapshot.users, snapshot.users_limit),
                "ip": counters(snapshot.ips, snapshot.ips_limit),
            }),
        ))
    }

    pub(super) fn metrics_prometheus(&self) -> Result<super::Response, ApiError> {
        let snapshot = self.throttle_snapshot()?;
        Ok(super::Response::prometheus(render(&snapshot)))
    }

    fn throttle_snapshot(&self) -> Result<Snapshot, ApiError> {
        let cutoff = now() - super::LOGIN_WINDOW;
        Ok(Snapshot {
            window: super::LOGIN_WINDOW,
            users: self
                .store
                .user_throttle_metrics(cutoff, super::LOGIN_ATTEMPTS)
                .map_err(ApiError::internal)?,
            users_limit: super::LOGIN_ATTEMPTS,
            ips: self
                .store
                .ip_throttle_metrics(cutoff, super::LOGIN_IP_ATTEMPTS)
                .map_err(ApiError::internal)?,
            ips_limit: super::LOGIN_IP_ATTEMPTS,
        })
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

fn render(snapshot: &Snapshot) -> String {
    let mut out = String::new();
    out.push_str("# HELP r3panel_login_throttle_window_seconds Login throttle window.\n");
    out.push_str("# TYPE r3panel_login_throttle_window_seconds gauge\n");
    out.push_str(&format!(
        "r3panel_login_throttle_window_seconds {}\n",
        snapshot.window
    ));
    out.push_str("# HELP r3panel_login_throttle_limit Failures allowed in the window.\n");
    out.push_str("# TYPE r3panel_login_throttle_limit gauge\n");
    counter_line(&mut out, "limit", "username", snapshot.users_limit as i64);
    counter_line(&mut out, "limit", "ip", snapshot.ips_limit as i64);
    out.push_str("# HELP r3panel_login_throttle_tracked Active throttle keys.\n");
    out.push_str("# TYPE r3panel_login_throttle_tracked gauge\n");
    counter_line(&mut out, "tracked", "username", snapshot.users.tracked);
    counter_line(&mut out, "tracked", "ip", snapshot.ips.tracked);
    out.push_str("# HELP r3panel_login_throttle_blocked Active keys at or above the limit.\n");
    out.push_str("# TYPE r3panel_login_throttle_blocked gauge\n");
    counter_line(&mut out, "blocked", "username", snapshot.users.blocked);
    counter_line(&mut out, "blocked", "ip", snapshot.ips.blocked);
    out.push_str("# HELP r3panel_login_throttle_failures Failures across active keys.\n");
    out.push_str("# TYPE r3panel_login_throttle_failures gauge\n");
    counter_line(&mut out, "failures", "username", snapshot.users.failures);
    counter_line(&mut out, "failures", "ip", snapshot.ips.failures);
    out
}

fn counter_line(out: &mut String, metric: &str, scope: &str, value: i64) {
    out.push_str(&format!(
        "r3panel_login_throttle_{metric}{{scope=\"{scope}\"}} {value}\n"
    ));
}
