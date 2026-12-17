//! In-process API request counters for Prometheus observability.

use std::collections::BTreeMap;

/// One API request counter row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiMetricRow {
    /// HTTP method.
    pub method: String,
    /// Matched route pattern (`unmatched` for unknown paths).
    pub route: String,
    /// HTTP response status.
    pub status: u16,
    /// Request count.
    pub count: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct ApiMetricKey {
    method: String,
    route: String,
    status: u16,
}

/// In-process API request counters (reset on service restart).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ApiMetrics {
    counts: BTreeMap<ApiMetricKey, u64>,
}

impl ApiMetrics {
    /// Record one handled request by method, matched route and status.
    pub fn record(&mut self, method: &str, route: &str, status: u16) {
        let key = ApiMetricKey {
            method: method.trim().to_ascii_uppercase(),
            route: route.to_string(),
            status,
        };
        *self.counts.entry(key).or_insert(0) += 1;
    }

    /// Deterministic counter rows.
    pub fn rows(&self) -> Vec<ApiMetricRow> {
        self.counts
            .iter()
            .map(|(key, count)| ApiMetricRow {
                method: key.method.clone(),
                route: key.route.clone(),
                status: key.status,
                count: *count,
            })
            .collect()
    }

    /// Total handled API requests.
    pub fn requests_total(&self) -> u64 {
        self.counts.values().sum()
    }

    /// Total handled API requests with status >= 400.
    pub fn failures_total(&self) -> u64 {
        self.counts
            .iter()
            .filter(|(key, _)| key.status >= 400)
            .map(|(_, count)| *count)
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn api_metrics_group_normalize_and_count_failures() {
        let mut metrics = ApiMetrics::default();
        metrics.record("get", "/v1/users/{user_id}", 200);
        metrics.record("GET", "/v1/users/{user_id}", 200);
        metrics.record("POST", "/v1/users", 403);
        metrics.record("GET", "unmatched", 404);
        assert_eq!(metrics.requests_total(), 4);
        assert_eq!(metrics.failures_total(), 2);
        let rows = metrics.rows();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].method, "GET");
        assert_eq!(rows[0].count, 2);
    }
}
