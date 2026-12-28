import { A } from "@solidjs/router";
import { For, Show, createEffect, createResource, createSignal, onCleanup, onMount } from "solid-js";
import { Badge, Card, ErrorBanner, KeyValue, KeyValueGrid, Loading, PageHeader, StatCard } from "../components/ui/Feedback";
import { Button } from "../components/ui/Button";
import { ConfirmDialog } from "../components/ui/ConfirmDialog";
import { toast } from "../components/ui/Toast";
import { api, apiErrorMessage } from "../lib/api";
import { formatBytes, formatDate, stateTone } from "../lib/format";
import { useRole } from "../lib/role";
import type { Jobs, Status, ThrottleMetrics, UpdateCheck, UpdateJob, UpdateLog, UpdateStatus } from "../lib/types";

const UPDATE_STAGES: Record<string, { label: string; percent: number }> = {
  pending: { label: "Queued for helper", percent: 0 },
  claimed: { label: "Claimed by helper", percent: 5 },
  preparing: { label: "Preparing update", percent: 6 },
  downloading: { label: "Downloading release", percent: 10 },
  verifying: { label: "Verifying release signature", percent: 22 },
  extracting: { label: "Extracting release", percent: 32 },
  preparing_assets: { label: "Preparing Adminer and Dufs assets", percent: 45 },
  validating: { label: "Validating staged release", percent: 55 },
  quiescing: { label: "Quiescing panel services", percent: 60 },
  backing_up: { label: "Backing up panel state", percent: 68 },
  preflighting: { label: "Preflighting database migration", percent: 75 },
  activating: { label: "Activating release files", percent: 82 },
  migrating: { label: "Migrating panel state", percent: 88 },
  starting_services: { label: "Restarting services and health check", percent: 94 },
  rolling_back: { label: "Rolling back release", percent: 90 },
  rolled_back: { label: "Rolled back", percent: 100 },
  completed: { label: "Completed", percent: 100 },
  worker_failed: { label: "Update worker failed", percent: 100 },
  spawn_failed: { label: "Could not start updater", percent: 100 },
  claim_failed: { label: "Could not claim job", percent: 100 },
  rollback_failed: { label: "Rollback failed", percent: 100 },
};

function updateStage(job: UpdateJob): { label: string; percent: number } {
  const key = job.stage || (job.status === "pending" ? "pending" : job.status);
  const known = UPDATE_STAGES[key];
  if (known) return known;
  return {
    label: key.replaceAll("_", " "),
    percent: job.status === "completed" || job.status === "failed" ? 100 : 50,
  };
}

function updatePercent(job: UpdateJob): number {
  if (job.status === "completed") return 100;
  const recorded = Number.isFinite(job.percent) ? Math.min(100, Math.max(0, job.percent)) : 0;
  if (recorded > 0 || job.status === "pending") return recorded;
  return updateStage(job).percent;
}

function updateLogLine(log: UpdateLog): string {
  const time = new Date(log.ts * 1000).toLocaleTimeString();
  return `${time} [${log.stage}] ${log.message}`;
}

function updateActive(data: UpdateStatus | undefined): boolean {
  if (!data) return false;
  return (
    data.check.status === "pending" ||
    data.check.status === "running" ||
    data.latest_job?.status === "pending" ||
    data.latest_job?.status === "running"
  );
}

function checkStatusLabel(status: string): string {
  switch (status) {
    case "pending":
      return "queued";
    case "running":
      return "checking…";
    case "completed":
      return "checked";
    case "failed":
      return "failed";
    default:
      return "not checked";
  }
}

function checkTone(status: string): "neutral" | "warn" | "good" | "danger" {
  switch (status) {
    case "pending":
    case "running":
      return "warn";
    case "completed":
      return "good";
    case "failed":
      return "danger";
    default:
      return "neutral";
  }
}

export function DashboardPage() {
  const role = useRole();
  const [status, statusActions] = createResource(() => api.get<Status>("/v1/status"));
  const [metrics, metricsActions] = createResource(() => api.get<ThrottleMetrics>("/v1/metrics"));
  const [jobs, jobsActions] = createResource(() => api.get<Jobs>("/v1/jobs"));
  const [update, updateActions] = createResource(() => api.get<UpdateStatus>("/v1/update"));
  const [polling, setPolling] = createSignal(false);
  const [checking, setChecking] = createSignal(false);
  const [confirmUpdate, setConfirmUpdate] = createSignal(false);
  let logEl: HTMLPreElement | undefined;

  function refresh(): void {
    void Promise.all([
      statusActions.refetch(),
      metricsActions.refetch(),
      jobsActions.refetch(),
      updateActions.refetch(),
    ]);
  }

  function syncPolling(): void {
    const current = update();
    if (current && updateActive(current)) setPolling(true);
    else if (current) setPolling(false);
  }

  async function refreshUpdate(): Promise<void> {
    try {
      await updateActions.refetch();
      syncPolling();
    } catch {
      // The panel briefly restarts during an update; keep polling.
    }
  }

  createEffect(() => {
    if (updateActive(update())) setPolling(true);
  });

  createEffect(() => {
    if (!polling()) return;
    const timer = window.setInterval(() => {
      void refreshUpdate();
    }, 1000);
    onCleanup(() => window.clearInterval(timer));
  });

  onMount(() => {
    const refreshWhenVisible = () => {
      if (document.visibilityState === "visible") void refreshUpdate();
    };
    const refreshOnFocus = () => {
      void refreshUpdate();
    };
    document.addEventListener("visibilitychange", refreshWhenVisible);
    window.addEventListener("focus", refreshOnFocus);
    window.addEventListener("pageshow", refreshOnFocus);
    onCleanup(() => {
      document.removeEventListener("visibilitychange", refreshWhenVisible);
      window.removeEventListener("focus", refreshOnFocus);
      window.removeEventListener("pageshow", refreshOnFocus);
    });
  });

  createEffect(() => {
    const count = update()?.logs.length ?? 0;
    if (logEl && count > 0) {
      logEl.scrollTop = logEl.scrollHeight;
    }
  });

  async function checkLatest(): Promise<void> {
    setChecking(true);
    try {
      await api.post<UpdateCheck>("/v1/update/check");
      toast.success("Latest-version check queued");
      await updateActions.refetch();
      syncPolling();
    } catch (failure) {
      toast.error(apiErrorMessage(failure));
    } finally {
      setChecking(false);
    }
  }

  async function installUpdate(): Promise<void> {
    const latest = update()?.latest_version;
    if (!latest) throw new Error("Check for the latest version first.");
    await api.post<UpdateJob>("/v1/update", { target_version: latest, confirm: true });
    toast.success(`Update job queued for r3panel ${latest}`);
    await updateActions.refetch();
    syncPolling();
  }

  const updateBusy = () => updateActive(update());
  const canCheck = () => Boolean(update()) && !checking() && !updateBusy();
  const canInstall = () =>
    Boolean(update()?.update_available && update()?.latest_version) && !updateBusy();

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
              <StatCard label="Hosting users" value={data().users_total} hint={`${data().users_running} running · ${data().users_stopped} stopped · ${data().users_suspended} suspended`} />
              <StatCard label="Domains" value={data().domains_total} hint={`${data().domains_verified} verified · ${data().domains_pending} pending`} />
              <StatCard label="Databases" value={data().databases_active} hint={`${data().databases_deleting} deleting`} />
              <StatCard label="Queue pending" value={data().queue_pending.length} hint={`${data().active_rename_jobs} active rename jobs`} tone={data().queue_pending.length > 0 ? "warn" : "good"} />
              <StatCard label="Bandwidth this month" value={formatBytes(data().bandwidth_used_bytes)} hint={`${data().bandwidth_period} · ${data().bandwidth_limited_users} limited`} />
              <StatCard label="Panel version" value={data().version} hint={`schema v${data().schema_version}`} />
            </div>

            <div class="grid-2">
              <Card title="Panel state" subtitle="Users, resources and runtime paths.">
                <KeyValueGrid>
                  <KeyValue label="Users">total {data().users_total}, running {data().users_running}, stopped {data().users_stopped}, suspended {data().users_suspended}, error {data().users_error}</KeyValue>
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

      <Card
        title="r3panel updates"
        subtitle="Check the latest published release and run a signed background update through the root helper."
      >
        <Show when={update.error}>
          <ErrorBanner message={apiErrorMessage(update.error)} />
        </Show>
        <Show when={update()} fallback={<Loading label="Loading update status…" />}>
          {(data) => (
            <>
              <div class="stat-grid">
                <StatCard
                  label="Current version"
                  value={data().current_version}
                  hint="installed r3panel binary"
                />
                <StatCard
                  label="Latest version"
                  value={data().latest_version ?? "Unknown"}
                  hint={
                    data().check.checked_at
                      ? `Checked ${formatDate(data().check.checked_at)}`
                      : "Not checked yet"
                  }
                  tone={data().latest_version ? (data().update_available ? "warn" : "good") : undefined}
                />
                <StatCard
                  label="Update job"
                  value={data().latest_job ? `#${data().latest_job?.id} ${data().latest_job?.status}` : "None"}
                  hint={
                    data().latest_job
                      ? `${updatePercent(data().latest_job as UpdateJob)}% · ${updateStage(data().latest_job as UpdateJob).label}`
                      : "No job requested"
                  }
                  tone={data().latest_job ? stateTone(data().latest_job?.status ?? "") : undefined}
                />
              </div>

              <div class="action-grid">
                <Button
                  type="button"
                  variant="secondary"
                  loading={checking()}
                  disabled={!canCheck()}
                  onClick={() => void checkLatest()}
                >
                  Check for latest version
                </Button>
                <Button
                  type="button"
                  variant="primary"
                  disabled={!canInstall()}
                  onClick={() => setConfirmUpdate(true)}
                >
                  {data().latest_version ? `Update to v${data().latest_version}` : "Update to latest"}
                </Button>
              </div>

              <KeyValueGrid>
                <KeyValue label="Installed">
                  r3panel {data().current_version}
                </KeyValue>
                <KeyValue label="Latest release">
                  {data().latest_version ? `v${data().latest_version}` : "Unknown — run a check"}
                </KeyValue>
                <KeyValue label="Latest check">
                  <span>
                    <Badge tone={checkTone(data().check.status)}>
                      {checkStatusLabel(data().check.status)}
                    </Badge>{" "}
                    <span class="muted">
                      {data().check.requested_at
                        ? `requested ${formatDate(data().check.requested_at)}`
                        : "no check requested"}
                    </span>
                  </span>
                </KeyValue>
                <KeyValue label="Availability">
                  <Badge
                    tone={
                      data().update_available
                        ? "warn"
                        : data().latest_version
                          ? "good"
                          : "neutral"
                    }
                  >
                    {data().update_available
                      ? "Update available"
                      : data().latest_version
                        ? "Up to date"
                        : "Not checked"}
                  </Badge>
                </KeyValue>
              </KeyValueGrid>

              <Show when={data().check.error}>
                <p class="text-danger">{data().check.error}</p>
              </Show>

              <Show
                when={data().latest_job}
                fallback={
                  <p class="hint">
                    No update jobs have been requested. The root helper picks up queued jobs in the
                    background and runs the signed updater.
                  </p>
                }
              >
                {(job) => {
                  const progress = () => updateStage(job());
                  const percent = () => updatePercent(job());
                  return (
                    <div class="notice">
                      <div>
                        <strong>
                          Update job #{job().id} → r3panel {job().target_version}
                        </strong>{" "}
                        <Badge tone={stateTone(job().status)}>{job().status}</Badge>
                      </div>
                      <div class="update-progress-header">
                        <span>
                          {progress().label}
                          {job().stage ? ` · stage ${job().stage}` : ""}
                        </span>
                        <strong>{percent()}%</strong>
                      </div>
                      <div
                        class="progress"
                        role="progressbar"
                        aria-valuemin="0"
                        aria-valuemax="100"
                        aria-valuenow={percent()}
                      >
                        <span
                          class={job().status === "failed" ? "is-danger" : ""}
                          style={{ width: `${percent()}%` }}
                        />
                      </div>
                      <KeyValueGrid>
                        <KeyValue label="Requested">{formatDate(job().requested_at)}</KeyValue>
                        <KeyValue label="Started">{formatDate(job().started_at)}</KeyValue>
                        <KeyValue label="Finished">{formatDate(job().finished_at)}</KeyValue>
                        <KeyValue label="Backup">
                          <code class="mono">{job().backup_dir || "—"}</code>
                        </KeyValue>
                      </KeyValueGrid>
                      <Show when={job().error}>
                        <span class="text-danger">{job().error}</span>
                      </Show>
                    </div>
                  );
                }}
              </Show>

              <div class="update-console-block">
                <strong>Terminal logs</strong>
                <pre class="code-block update-console" ref={logEl}>
                  {data().logs.length > 0
                    ? data().logs.map(updateLogLine).join("\n")
                    : "No terminal output recorded yet."}
                </pre>
              </div>

              <p class="hint">
                The helper verifies release signatures and preflights migrations before activating an
                update. Hosted sites keep serving while the panel control plane restarts briefly.
              </p>
            </>
          )}
        </Show>
        <ConfirmDialog
          open={confirmUpdate()}
          title="Install r3panel update"
          message={`Queue an update to r3panel ${update()?.latest_version ?? ""}? The root helper will pick it up and run it in the background while hosted sites stay up.`}
          confirmLabel="Start update"
          onConfirm={installUpdate}
          onClose={() => setConfirmUpdate(false)}
        />
      </Card>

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
