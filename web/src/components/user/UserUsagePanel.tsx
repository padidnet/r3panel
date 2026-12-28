import { Show, createResource } from "solid-js";
import { Badge, Card, ErrorBanner } from "../ui/Feedback";
import { api, apiErrorMessage } from "../../lib/api";
import { formatBytes, formatDate } from "../../lib/format";
import type { User, UserUsage } from "../../lib/types";

function percentText(value: number | null): string {
  return value === null ? "unlimited" : `${value}%`;
}

export function UserUsagePanel(props: { user: User }) {
  const [usage, usageActions] = createResource(() => props.user.id, (id) =>
    api.get<UserUsage>(`/v1/users/${id}/usage`),
  );
  return (
    <Card
      title="Resource usage"
      subtitle="Latest helper-measured home disk, database, quota and systemd slice counters."
      actions={
        <button type="button" class="btn btn-secondary btn-sm" onClick={() => void usageActions.refetch()}>
          Refresh
        </button>
      }
    >
      <Show when={usage.error}>
        <ErrorBanner message={apiErrorMessage(usage.error)} />
      </Show>
      <Show when={usage()} fallback={<div class="loading">Loading resource usage…</div>}>
        {(view) => (
          <div class="stack">
            <Show when={view().over_quota}>
              <ErrorBanner
                message={
                  view().database_over_quota
                    ? "Account is over its combined disk + database quota; database write privileges are restricted to recovery operations (select/delete/drop)."
                    : "Account is over its combined disk + database quota."
                }
              />
            </Show>
            <dl class="key-value-grid">
              <div class="key-value"><dt>Total usage</dt><dd>{formatBytes(view().total_bytes)} <Badge tone={view().over_quota ? "danger" : "good"}>{percentText(view().percent)}</Badge></dd></div>
              <div class="key-value"><dt>Quota</dt><dd>{view().quota_mb === 0 ? "Unlimited" : formatBytes(view().quota_bytes)}</dd></div>
              <div class="key-value"><dt>Home files</dt><dd>{formatBytes(view().disk_bytes)}</dd></div>
              <div class="key-value"><dt>Databases</dt><dd>{formatBytes(view().database_bytes)} <Show when={view().database_over_quota}><Badge tone="danger">write-limited</Badge></Show></dd></div>
              <div class="key-value"><dt>CPU time</dt><dd>{(view().cpu_usage_usec / 1_000_000).toFixed(2)} s</dd></div>
              <div class="key-value"><dt>Memory</dt><dd>{formatBytes(view().memory_bytes)}</dd></div>
              <div class="key-value"><dt>Tasks</dt><dd>{view().tasks}</dd></div>
              <div class="key-value"><dt>Block IO</dt><dd>read {formatBytes(view().io_read_bytes)} · write {formatBytes(view().io_write_bytes)}</dd></div>
              <div class="key-value"><dt>App logs</dt><dd>{formatBytes(view().app_log_bytes)}</dd></div>
              <div class="key-value"><dt>Cron logs</dt><dd>{formatBytes(view().cron_log_bytes)}</dd></div>
              <div class="key-value"><dt>Measured</dt><dd>{view().updated_at > 0 ? formatDate(view().updated_at) : "Not measured yet"}</dd></div>
            </dl>
          </div>
        )}
      </Show>
    </Card>
  );
}
