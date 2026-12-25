import { For, Show, createResource } from "solid-js";
import { Button } from "../components/ui/Button";
import { Badge, Card, ErrorBanner, PageHeader } from "../components/ui/Feedback";
import { DataTable, type Column } from "../components/ui/DataTable";
import { api, apiErrorMessage } from "../lib/api";
import { formatDate, stateTone } from "../lib/format";
import { isRoot } from "../lib/session";
import type { Jobs, RenameJob } from "../lib/types";

export function JobsPage() {
  const [jobs, jobsActions] = createResource(() => api.get<Jobs>("/v1/jobs"));

  const columns: Column<RenameJob>[] = [
    { header: "ID", render: (job) => <code class="mono">{job.id}</code> },
    { header: "User", render: (job) => `${job.old_username} → ${job.new_username}` },
    { header: "Status", render: (job) => <Badge tone={stateTone(job.status)}>{job.status}</Badge> },
    { header: "Stage", render: (job) => job.stage },
    { header: "Backup", render: (job) => <code class="mono">{job.backup_dir || "—"}</code> },
    { header: "Error", render: (job) => job.error || "—" },
    { header: "Updated", render: (job) => formatDate(job.updated_at) },
    { header: "Completed", render: (job) => formatDate(job.completed_at) },
  ];

  if (!isRoot()) {
    return (
      <div class="stack">
        <ErrorBanner message="Only root administrators can inspect queue and maintenance jobs." />
      </div>
    );
  }

  return (
    <div class="stack">
      <PageHeader
        title="Jobs"
        subtitle="Pending helper queue ids and active rename maintenance jobs."
        actions={
          <Button type="button" variant="secondary" size="sm" onClick={() => void jobsActions.refetch()}>
            Refresh
          </Button>
        }
      />
      <Show when={jobs.error}>
        <ErrorBanner message={apiErrorMessage(jobs.error)} />
      </Show>
      <Show when={jobs()}>
        {(data) => (
          <>
            <Card title="Queue" subtitle="User ids waiting for the root helper.">
              <Show when={data().queue_pending.length > 0} fallback={<p class="muted">Queue is empty.</p>}>
                <div class="chip-list">
                  <For each={data().queue_pending}>{(id) => <code class="chip">{id}</code>}</For>
                </div>
              </Show>
            </Card>
            <Card title="Active rename jobs" subtitle="Admin-only username rename operations with backup and rollback.">
              <DataTable columns={columns} rows={data().active_rename_jobs} empty="No active rename jobs." />
            </Card>
          </>
        )}
      </Show>
    </div>
  );
}
