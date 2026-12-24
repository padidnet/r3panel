import { A } from "@solidjs/router";
import { For, Show, createResource } from "solid-js";
import { Badge, Card, ErrorBanner, KeyValue, KeyValueGrid, Loading, PageHeader, StatCard } from "../components/ui/Feedback";
import { Button } from "../components/ui/Button";
import { api, apiErrorMessage } from "../lib/api";
import { formatBytes, formatDate } from "../lib/format";
import { useRole } from "../lib/role";
import type { Jobs, Status, ThrottleMetrics } from "../lib/types";

export function DashboardPage() {
  const role = useRole();
  const [status, statusActions] = createResource(() => api.get<Status>("/v1/status"));
  const [metrics, metricsActions] = createResource(() => api.get<ThrottleMetrics>("/v1/metrics"));
  const [jobs, jobsActions] = createResource(() => api.get<Jobs>("/v1/jobs"));

  function refresh(): void {
    void Promise.all([statusActions.refetch(), metricsActions.refetch(), jobsActions.refetch()]);
  }

  return (
    <div class="stack">
      <PageHeader
        title="Dashboard"
        subtitle="Live panel state, helper health, bandwidth and login throttling."
        actions={
          <Button type="button" variant="secondary" size="sm" onClick={refresh}>
            Refresh
          </Button>
        }
      />

      <Show when={status.error}>
        <ErrorBanner message={apiErrorMessage(status.error)} />
      </Show>
      <Show when={status()} fallback={<Loading label="Loading panel status…" />}>
        {(data) => (
          <>
            <div class="stat-grid">
              <StatCard label="Hosting users" value={data().users_total} hint={`${data().users_running} running · ${data().users_stopped} stopped`} />
              <StatCard label="Domains" value={data().domains_total} hint={`${data().domains_verified} verified · ${data().domains_pending} pending`} />
              <StatCard label="Databases" value={data().databases_active} hint={`${data().databases_deleting} deleting`} />
              <StatCard label="Queue pending" value={data().queue_pending.length} hint={`${data().active_rename_jobs} active rename jobs`} tone={data().queue_pending.length > 0 ? "warn" : "good"} />
              <StatCard label="Bandwidth this month" value={formatBytes(data().bandwidth_used_bytes)} hint={`${data().bandwidth_period} · ${data().bandwidth_limited_users} limited`} />
              <StatCard label="Panel version" value={data().version} hint={`schema v${data().schema_version}`} />
            </div>

            <div class="grid-2">
              <Card title="Panel state" subtitle="Users, resources and runtime paths.">
                <KeyValueGrid>
                  <KeyValue label="Users">total {data().users_total}, running {data().users_running}, stopped {data().users_stopped}, error {data().users_error}</KeyValue>
                  <KeyValue label="Flags">disabled {data().users_disabled}, root {data().users_root}</KeyValue>
                  <KeyValue label="Packages">{data().packages}</KeyValue>
                  <KeyValue label="Domains">total {data().domains_total}, verified {data().domains_verified}, pending {data().domains_pending}, failing {data().domains_failing}</KeyValue>
                  <KeyValue label="Databases">active {data().databases_active}, deleting {data().databases_deleting}, backup records {data().database_backups}</KeyValue>
                  <KeyValue label="Resources">SSH keys {data().ssh_keys}, cron jobs {data().cron_jobs}</KeyValue>
                  <KeyValue label="Secrets key">
                    <Badge tone={data().secrets_key_ready ? "good" : "danger"}>
                      {data().secrets_key_ready ? "ready" : "not ready"}
                    </Badge>
                  </KeyValue>
                  <KeyValue label="State dir"><code class="mono">{data().state_dir}</code></KeyValue>
                  <KeyValue label="User root"><code class="mono">{data().user_root}</code></KeyValue>
                  <KeyValue label="Run dir"><code class="mono">{data().run_dir}</code></KeyValue>
                </KeyValueGrid>
              </Card>

              <Card
                title="Helper and queue"
                subtitle="The root helper drains queued state changes."
                actions={
                  <Show when={jobs()}>
                    {(job) => (
                      <Badge tone={job().queue_pending.length > 0 ? "warn" : "good"}>
                        {job().queue_pending.length} queued
                      </Badge>
                    )}
                  </Show>
                }
              >
                <Show when={jobs.error}>
                  <ErrorBanner message={apiErrorMessage(jobs.error)} />
                </Show>
                <Show when={jobs()} fallback={<Loading />}>
                  {(job) => (
                    <KeyValueGrid>
                      <KeyValue label="Pending queue ids">
                        <Show when={job().queue_pending.length > 0} fallback="none">
                          <span class="chip-list">
                            <For each={job().queue_pending}>{(id) => <code class="chip">{id}</code>}</For>
                          </span>
                        </Show>
                      </KeyValue>
                      <KeyValue label="Active rename jobs">
                        <Show when={job().active_rename_jobs.length > 0} fallback="none">
                          <Show when={job().active_rename_jobs[0]}>
                            {(rename) => (
                              <span>
                                {rename().old_username} → {rename().new_username} <Badge tone="warn">{rename().status}</Badge>
                              </span>
                            )}
                          </Show>
                        </Show>
                      </KeyValue>
                    </KeyValueGrid>
                  )}
                </Show>
                <Show when={metrics()}>
                  {(metric) => (
                    <KeyValueGrid>
                      <KeyValue label="Helper runs">{metric().helper.runs_total}</KeyValue>
                      <KeyValue label="Failures">{metric().helper.failures_total} total, {metric().helper.consecutive_failures} consecutive</KeyValue>
                      <KeyValue label="Last run">{formatDate(metric().helper.last_started_at)}</KeyValue>
                      <KeyValue label="Last success">{formatDate(metric().helper.last_success_at)}</KeyValue>
                      <Show when={metric().helper.last_error}>
                        <KeyValue label="Last error"><span class="text-danger">{metric().helper.last_error}</span></KeyValue>
                      </Show>
                    </KeyValueGrid>
                  )}
                </Show>
              </Card>
            </div>
          </>
        )}
      </Show>

      <Show when={metrics.error}>
        <ErrorBanner message={apiErrorMessage(metrics.error)} />
      </Show>
      <Show when={metrics()}>
        {(metric) => (
          <div class="grid-2">
            <Card title="Login throttling" subtitle={`${metric().window_seconds} second window.`}>
              <div class="stat-grid stat-grid-compact">
                <StatCard label="Usernames tracked" value={metric().username.tracked} hint={`${metric().username.failures} failures · limit ${metric().username.limit}`} />
                <StatCard label="Usernames blocked" value={metric().username.blocked} tone={metric().username.blocked > 0 ? "warn" : "good"} />
                <StatCard label="IP keys tracked" value={metric().ip.tracked} hint={`${metric().ip.failures} failures · limit ${metric().ip.limit}`} />
                <StatCard label="IP keys blocked" value={metric().ip.blocked} tone={metric().ip.blocked > 0 ? "warn" : "good"} />
              </div>
            </Card>
            <Card title="Users and domains" subtitle="Operational aggregates.">
              <KeyValueGrid>
                <KeyValue label="Users">total {metric().users.total}, disabled {metric().users.disabled}, root {metric().users.root}</KeyValue>
                <KeyValue label="By state">
                  <span class="chip-list">
                    <For each={Object.entries(metric().users.by_state)}>
                      {([state, count]) => <Badge>{state}: {count}</Badge>}
                    </For>
                  </span>
                </KeyValue>
                <KeyValue label="Domains">total {metric().domains.total}</KeyValue>
                <KeyValue label="Domain states">
                  <span class="chip-list">
                    <For each={Object.entries(metric().domains.by_status)}>
                      {([status, count]) => <Badge>{status}: {count}</Badge>}
                    </For>
                  </span>
                </KeyValue>
                <KeyValue label="Bandwidth">
                  {metric().bandwidth.period}: {formatBytes(metric().bandwidth.used_bytes)}, {metric().bandwidth.limited_users} limited
                </KeyValue>
              </KeyValueGrid>
              <p class="hint">
                <A href={role.href("/metrics")}>Open detailed metrics</A>
              </p>
            </Card>
          </div>
        )}
      </Show>

      <Show when={status()}>
        {(data) => (
          <Card title="Bandwidth" subtitle="Monthly nginx-attributed transfer.">
            <p class="metric-line">
              <strong>{formatBytes(data().bandwidth_used_bytes)}</strong> in {data().bandwidth_period}
              {data().bandwidth_limited_users > 0 ? ` · ${data().bandwidth_limited_users} user(s) over limit` : " · no users limited"}
            </p>
          </Card>
        )}
      </Show>

      <Show when={jobs.error}>
        <ErrorBanner message={apiErrorMessage(jobs.error)} />
      </Show>
    </div>
  );
}
