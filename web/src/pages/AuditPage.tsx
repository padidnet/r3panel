import { Show, createResource, createSignal } from "solid-js";
import { Button } from "../components/ui/Button";
import { Badge, Card, ErrorBanner, PageHeader } from "../components/ui/Feedback";
import { DataTable, type Column } from "../components/ui/DataTable";
import { Select } from "../components/ui/Inputs";
import { api, apiErrorMessage } from "../lib/api";
import { formatDate, humanizeAction } from "../lib/format";
import { isRoot } from "../lib/session";
import type { AuditEntry } from "../lib/types";

const limits = ["25", "50", "100", "200", "500", "1000"];

export function AuditPage() {
  const [limit, setLimit] = createSignal(50);
  const [entries, entriesActions] = createResource(() => limit(), (value) => api.get<AuditEntry[]>(`/v1/audit/${value}`));

  const columns: Column<AuditEntry>[] = [
    { header: "ID", render: (entry) => <code class="mono">{entry.id}</code> },
    { header: "Time", render: (entry) => formatDate(entry.ts) },
    { header: "Actor", render: (entry) => entry.user_id === null ? "system" : `#${entry.user_id}` },
    { header: "Target", render: (entry) => entry.target_user_id === null ? "—" : `#${entry.target_user_id}` },
    { header: "Action", render: (entry) => <Badge tone="info">{humanizeAction(entry.action)}</Badge> },
    { header: "Detail", render: (entry) => <span class="detail-cell">{entry.detail || "—"}</span> },
  ];

  if (!isRoot()) {
    return (
      <div class="stack">
        <ErrorBanner message="Only root administrators can read the audit log." />
      </div>
    );
  }

  return (
    <div class="stack">
      <PageHeader
        title="Audit"
        subtitle="Recent authenticated and helper mutations."
        actions={
          <Button type="button" variant="secondary" size="sm" onClick={() => void entriesActions.refetch()}>
            Refresh
          </Button>
        }
      />
      <Card>
        <div class="toolbar">
          <div class="toolbar-field">
            <span class="field-label">Record limit</span>
            <Select value={String(limit())} onChange={(event) => setLimit(Number(event.currentTarget.value))}>
              {limits.map((value) => <option value={value}>{value} records</option>)}
            </Select>
          </div>
        </div>
        <Show when={entries.error}>
          <ErrorBanner message={apiErrorMessage(entries.error)} />
        </Show>
        <Show when={entries()} fallback={<div class="loading">Loading audit log…</div>}>
          <DataTable columns={columns} rows={entries() ?? []} empty="No audit records." />
        </Show>
      </Card>
    </div>
  );
}
