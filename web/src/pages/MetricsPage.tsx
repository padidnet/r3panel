import { Show, createResource } from "solid-js";
import { Button } from "../components/ui/Button";
import { Badge, Card, ErrorBanner, KeyValue, KeyValueGrid, PageHeader, StatCard } from "../components/ui/Feedback";
import { api, apiErrorMessage } from "../lib/api";
import { formatBytes, formatDate } from "../lib/format";
import { isRoot } from "../lib/session";
import { withBase } from "../lib/base";
import type { ThrottleMetrics } from "../lib/types";

export function MetricsPage() {
  const [metrics, metricsActions] = createResource(() => api.get<ThrottleMetrics>("/v1/metrics"));

  if (!isRoot()) {
    return (
      <div class="stack">
        <ErrorBanner message="Only root administrators can read aggregate panel metrics." />
      </div>
    );
  }

  return (
    <div class="stack">
      <PageHeader
        title="Metrics"
        subtitle="Aggregate throttle counters, helper state and operational gauges."
        actions={
          <div class="page-actions">
            <a class="btn btn-secondary btn-sm" href={withBase("/v1/metrics/prometheus")} target="_blank" rel="noopener">
              Prometheus text
            </a>
            <Button type="button" variant="secondary" size="sm" onClick={() => void metricsActions.refetch()}>
              Refresh
            </Button>
          </div>
        }
      />
      <Show when={metrics.error}>
        <ErrorBanner message={apiErrorMessage(metrics.error)} />
      </Show>
      <Show when={metrics()} fallback={<div class="loading">Loading metrics…</div>}>
        {(data) => (
          <>
            <div class="stat-grid">
              <StatCard label="Helper runs" value={data().helper.runs_total} hint={`${data().helper.failures_total} failures`} />
              <StatCard label="Queue pending" value={data().helper.queue_pending} hint={`${data().helper.active_rename_jobs} rename jobs`} />
              <StatCard label="Bandwidth" value={formatBytes(data().bandwidth.used_bytes)} hint={`${data().bandwidth.period} · ${data().bandwidth.limited_users} limited`} />
              <StatCard label="Users" value={data().users.total} hint={`${data().users.disabled} disabled · ${data().users.root} root · ${data().users.by_state.suspended ?? 0} suspended`} />
              <StatCard label="Tracked disk" value={formatBytes(data().capacity.disk_bytes)} hint={`${data().capacity.usage_snapshots} usage snapshots`} />
              <StatCard label="Tracked databases" value={formatBytes(data().capacity.database_bytes)} hint={`${data().capacity.database_restricted_users} DB restricted`} />
              <StatCard label="Apps & jobs" value={`${data().capacity.apps_enabled}/${data().capacity.apps_total}`} hint={`${data().capacity.app_deployments_active} deploys · ${data().capacity.account_backups_active} active backups`} />
              <StatCard label="API requests" value={data().api.requests_total} hint={`${data().api.failures_total} failures · ${data().api.series} series`} />
            </div>
            <div class="grid-2">
              <Card title="Login throttling" subtitle={`${data().window_seconds}s window`}>
                <KeyValueGrid>
                  <KeyValue label="Username keys">
                    {data().username.tracked} tracked · {data().username.blocked} blocked · {data().username.failures} failures · limit {data().username.limit}
                  </KeyValue>
                  <KeyValue label="IP keys">
                    {data().ip.tracked} tracked · {data().ip.blocked} blocked · {data().ip.failures} failures · limit {data().ip.limit}
                  </KeyValue>
                </KeyValueGrid>
              </Card>
              <Card title="Helper state">
                <KeyValueGrid>
                  <KeyValue label="Consecutive failures">{data().helper.consecutive_failures}</KeyValue>
                  <KeyValue label="Last started">{formatDate(data().helper.last_started_at)}</KeyValue>
                  <KeyValue label="Last finished">{formatDate(data().helper.last_finished_at)}</KeyValue>
                  <KeyValue label="Last success">{formatDate(data().helper.last_success_at)}</KeyValue>
                  <KeyValue label="Last error">{data().helper.last_error || "—"}</KeyValue>
                </KeyValueGrid>
              </Card>
            </div>
            <div class="grid-2">
              <Card title="Capacity & usage" subtitle="Latest helper usage snapshots and job activity.">
                <KeyValueGrid>
                  <KeyValue label="Usage snapshots">
                    {data().capacity.usage_snapshots} stored · {data().capacity.database_restricted_users} DB restricted
                  </KeyValue>
                  <KeyValue label="Tracked disk">{formatBytes(data().capacity.disk_bytes)}</KeyValue>
                  <KeyValue label="Tracked databases">{formatBytes(data().capacity.database_bytes)}</KeyValue>
                  <KeyValue label="Apps">{data().capacity.apps_enabled} enabled / {data().capacity.apps_total} total</KeyValue>
                  <KeyValue label="Active jobs">
                    {data().capacity.app_deployments_active} deploys · {data().capacity.account_backups_active} account backups
                  </KeyValue>
                </KeyValueGrid>
              </Card>
              <Card title="API traffic" subtitle="In-process counters since r3panel.service started.">
                <KeyValueGrid>
                  <KeyValue label="Requests">{data().api.requests_total}</KeyValue>
                  <KeyValue label="Failures (4xx/5xx)">{data().api.failures_total}</KeyValue>
                  <KeyValue label="Route series">{data().api.series}</KeyValue>
                  <KeyValue label="Users by state">
                    <span class="inline-badges">
                      <Badge tone="good">running {data().users.by_state.running ?? 0}</Badge>
                      <Badge tone="warn">stopped {data().users.by_state.stopped ?? 0}</Badge>
                      <Badge tone="danger">suspended {data().users.by_state.suspended ?? 0}</Badge>
                      <Badge tone="neutral">error {data().users.by_state.error ?? 0}</Badge>
                    </span>
                  </KeyValue>
                </KeyValueGrid>
              </Card>
            </div>
            <Card title="Raw JSON">
              <pre class="code-block">{JSON.stringify(data(), null, 2)}</pre>
            </Card>
          </>
        )}
      </Show>
    </div>
  );
}
