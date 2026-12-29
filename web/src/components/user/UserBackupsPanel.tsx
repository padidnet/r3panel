import { Show, createEffect, createResource, createSignal, onCleanup } from "solid-js";
import { Button } from "../ui/Button";
import { ConfirmDialog } from "../ui/ConfirmDialog";
import { Badge, Card, ErrorBanner } from "../ui/Feedback";
import { DataTable, type Column } from "../ui/DataTable";
import { Field, TextInput } from "../ui/Inputs";
import { Modal } from "../ui/Modal";
import { PlusIcon } from "../ui/Icons";
import { toast } from "../ui/Toast";
import { api, apiErrorMessage } from "../../lib/api";
import { formatBytes, formatDate } from "../../lib/format";
import type { AccountBackup, User } from "../../lib/types";

export function UserBackupsPanel(props: { user: User }) {
  const [jobs, jobsActions] = createResource(() => props.user.id, (id) =>
    api.get<AccountBackup[]>(`/v1/users/${id}/backups`),
  );
  const [restoring, setRestoring] = createSignal<AccountBackup | null>(null);
  const [importOpen, setImportOpen] = createSignal(false);
  const [archivePath, setArchivePath] = createSignal("");
  const [formError, setFormError] = createSignal("");

  createEffect(() => {
    if (!(jobs() ?? []).some((job) => job.status === "pending" || job.status === "running")) return;
    const timer = window.setInterval(() => {
      void jobsActions.refetch();
    }, 2000);
    onCleanup(() => window.clearInterval(timer));
  });

  async function createBackup(): Promise<void> {
    try {
      await api.post<AccountBackup>(`/v1/users/${props.user.id}/backups`, {});
      toast.success("Full account backup queued");
      await jobsActions.refetch();
    } catch (failure) {
      toast.error(apiErrorMessage(failure));
    }
  }

  async function restoreBackup(backupId: number, path?: string): Promise<void> {
    try {
      await api.post<AccountBackup>(`/v1/users/${props.user.id}/backups/restore`, {
        ...(path ? { archive_path: path } : { backup_id: backupId }),
        confirm: true,
      });
      toast.success("Restore job queued");
      setRestoring(null);
      setImportOpen(false);
      setArchivePath("");
      await jobsActions.refetch();
    } catch (failure) {
      setFormError(apiErrorMessage(failure));
      if (!path) toast.error(apiErrorMessage(failure));
    }
  }

  const tone = (job: AccountBackup): "good" | "danger" | "warn" =>
    job.status === "completed" ? "good" : job.status === "failed" ? "danger" : "warn";

  const columns: Column<AccountBackup>[] = [
    { header: "Job", render: (job) => <strong>#{job.id}</strong> },
    { header: "Operation", render: (job) => <Badge tone="neutral">{job.operation}</Badge> },
    { header: "Status", render: (job) => <Badge tone={tone(job)}>{job.status}</Badge> },
    {
      header: "Progress",
      render: (job) => (
        <span>
          {job.progress}%{job.stage ? ` · ${job.stage}` : ""}
        </span>
      ),
    },
    {
      header: "Archive",
      render: (job) => (
        <div class="copy-stack">
          <code class="mono">{job.archive_path || "—"}</code>
          <Show when={job.size_bytes > 0}>
            <span class="hint">{formatBytes(job.size_bytes)}</span>
          </Show>
          <Show when={job.offsite_path}>
            <Badge tone="good">off-host copy verified</Badge>
            <span class="hint mono">{job.offsite_path}</span>
          </Show>
          <Show when={job.error}>
            <span class="hint">{job.error}</span>
          </Show>
        </div>
      ),
    },
    { header: "Created", render: (job) => formatDate(job.created_at) },
    {
      header: "",
      render: (job) => (
        <Show when={job.operation === "backup" && job.status === "completed"}>
          <Button type="button" size="sm" variant="secondary" onClick={() => setRestoring(job)}>
            Restore
          </Button>
        </Show>
      ),
    },
  ];

  return (
    <div class="stack">
      <Card
        title="Full account backups"
        subtitle="Archives include home files (excluding .r3panel) and every active database. Archives live under .r3panel/backups and count against the quota; when root configures scheduling/off-host storage, verified root-owned copies are noted below. Restore overwrites files and database tables in place."
        actions={
          <span class="row-actions">
            <Button type="button" size="sm" variant="secondary" onClick={() => void jobsActions.refetch()}>
              Refresh
            </Button>
            <Button type="button" size="sm" variant="secondary" onClick={() => { setFormError(""); setImportOpen(true); }}>
              Import archive
            </Button>
            <Button type="button" variant="primary" size="sm" icon={<PlusIcon class="btn-icon" />} onClick={() => void createBackup()}>
              Create backup
            </Button>
          </span>
        }
      >
        <Show when={jobs.error}>
          <ErrorBanner message={apiErrorMessage(jobs.error)} />
        </Show>
        <Show when={jobs()} fallback={<div class="loading">Loading backups…</div>}>
          <DataTable columns={columns} rows={jobs() ?? []} empty="No account backup jobs yet." />
        </Show>
        <p class="hint">
          Download or upload export archives through Files/SFTP. Restoring an archive for another installation requires the same username. Root-configured off-host restore drills copy the verified off-host archive back into <code class="mono">.r3panel/backups/</code> and use Import archive (see the operations runbook).
        </p>
      </Card>

      <Modal
        open={importOpen()}
        title="Import backup archive"
        onClose={() => { setImportOpen(false); setFormError(""); }}
      >
        <div class="form">
          <div class="form-description">
            Restore from an uploaded r3panel export archive. The path is relative to the user's home and must point to a regular file; existing files and tables are overwritten.
          </div>
          <Field label="Archive path" required hint="For example backups/export.tar.gz">
            <TextInput value={archivePath()} placeholder="backups/export.tar.gz" onInput={(event) => setArchivePath(event.currentTarget.value)} />
          </Field>
          <Show when={formError()}>
            <ErrorBanner message={formError()} />
          </Show>
          <div class="modal-actions">
            <Button type="button" variant="secondary" onClick={() => { setImportOpen(false); setFormError(""); }}>Cancel</Button>
            <Button
              type="button"
              variant="primary"
              disabled={!archivePath().trim()}
              onClick={() => void restoreBackup(0, archivePath().trim())}
            >
              Restore archive
            </Button>
          </div>
        </div>
      </Modal>

      <ConfirmDialog
        open={restoring() !== null}
        title="Restore account backup"
        message={`Restore job #${restoring()?.id ?? ""} (${restoring()?.archive_path ?? ""}) into ${props.user.username}? Existing files and database tables are overwritten.`}
        confirmLabel="Restore"
        danger
        onConfirm={() => { const job = restoring(); return job ? restoreBackup(job.id) : Promise.resolve(); }}
        onClose={() => setRestoring(null)}
      />
    </div>
  );
}
