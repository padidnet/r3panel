import { Show, createResource, createSignal } from "solid-js";
import { Button } from "../ui/Button";
import { ConfirmDialog } from "../ui/ConfirmDialog";
import { Badge, Card, ErrorBanner } from "../ui/Feedback";
import { DataTable, type Column } from "../ui/DataTable";
import { FormModal, type FieldSpec } from "../ui/FormModal";
import { PlusIcon } from "../ui/Icons";
import { toast } from "../ui/Toast";
import { api, apiErrorMessage } from "../../lib/api";
import { withBase } from "../../lib/base";
import { formatDate } from "../../lib/format";
import type { CronJob, User } from "../../lib/types";

const cronFields: FieldSpec[] = [
  { name: "schedule", label: "Schedule", required: true, placeholder: "*/5 * * * *", hint: "Standard five-field cron expression (UTC)." },
  { name: "command", label: "Command", type: "textarea", required: true, placeholder: "php /home/shop/public_html/cron.php", hint: "Arbitrary shell command run as the tenant user." },
  { name: "enabled", label: "Enabled", type: "checkbox", defaultValue: true },
  { name: "timeout_seconds", label: "Timeout (seconds)", type: "number", min: 0, placeholder: "3600", hint: "Zero disables the timeout." },
  { name: "memory_mb", label: "Virtual memory limit (MiB)", type: "number", min: 0, placeholder: "512", hint: "Zero disables ulimit -v." },
];

export function UserCronPanel(props: { user: User }) {
  const [jobs, jobsActions] = createResource(() => props.user.id, (id) =>
    api.get<CronJob[]>(`/v1/users/${id}/cron`),
  );
  const [addOpen, setAddOpen] = createSignal(false);
  const [editing, setEditing] = createSignal<CronJob | null>(null);
  const [removing, setRemoving] = createSignal<CronJob | null>(null);

  async function createJob(values: Record<string, unknown>): Promise<void> {
    await api.post<CronJob>(`/v1/users/${props.user.id}/cron`, values);
    toast.success("Cron job added");
    setAddOpen(false);
    await jobsActions.refetch();
  }

  async function updateJob(values: Record<string, unknown>): Promise<void> {
    const target = editing();
    if (!target) return;
    await api.patch<CronJob>(`/v1/users/${props.user.id}/cron/${target.id}`, values);
    toast.success("Cron job updated");
    setEditing(null);
    await jobsActions.refetch();
  }

  async function toggleJob(job: CronJob): Promise<void> {
    try {
      await api.patch<CronJob>(`/v1/users/${props.user.id}/cron/${job.id}`, { enabled: !job.enabled });
      toast.success(`Cron job ${job.enabled ? "disabled" : "enabled"}`);
      await jobsActions.refetch();
    } catch (failure) {
      toast.error(apiErrorMessage(failure));
    }
  }

  async function removeJob(): Promise<void> {
    const target = removing();
    if (!target) return;
    await api.delete(`/v1/users/${props.user.id}/cron/${target.id}`);
    toast.success("Cron job removed");
    setRemoving(null);
    await jobsActions.refetch();
  }

  const columns: Column<CronJob>[] = [
    { header: "ID", render: (job) => <code class="mono">{job.id}</code> },
    { header: "Schedule", render: (job) => <code class="mono">{job.schedule}</code> },
    { header: "Command", render: (job) => <code class="mono command-cell">{job.command}</code> },
    {
      header: "State",
      render: (job) => <Badge tone={job.enabled ? "good" : "neutral"}>{job.enabled ? "enabled" : "disabled"}</Badge>,
    },
    { header: "Limits", render: (job) => `${job.timeout_seconds}s · ${job.memory_mb} MiB` },
    { header: "Updated", render: (job) => formatDate(job.updated_at) },
    {
      header: "Log",
      render: (job) => (
        <a
          class="link-action"
          href={withBase(`/files/${props.user.username}/${job.log_file}`)}
          target="_blank"
          rel="noopener"
        >
          open log
        </a>
      ),
    },
    {
      header: "",
      render: (job) => (
        <span class="row-actions">
          <Button type="button" size="sm" variant="secondary" onClick={() => void toggleJob(job)}>
            {job.enabled ? "Disable" : "Enable"}
          </Button>
          <Button type="button" size="sm" variant="secondary" onClick={() => setEditing(job)}>
            Edit
          </Button>
          <Button type="button" size="sm" variant="danger" onClick={() => setRemoving(job)}>
            Remove
          </Button>
        </span>
      ),
    },
  ];

  return (
    <div class="stack">
      <Card
        title="Manage cronjobs"
        subtitle="Root cron dispatches transient systemd units inside the user's standard slice."
        actions={
          <Button type="button" variant="primary" size="sm" icon={<PlusIcon class="btn-icon" />} onClick={() => setAddOpen(true)}>
            Add cron job
          </Button>
        }
      >
        <Show when={jobs.error}>
          <ErrorBanner message={apiErrorMessage(jobs.error)} />
        </Show>
        <Show when={jobs()} fallback={<div class="loading">Loading cron jobs…</div>}>
          <DataTable columns={columns} rows={jobs() ?? []} empty="No cron jobs configured." />
        </Show>
        <p class="hint">
          Logs are stored under the user's home at <code class="mono">logs/cron/&lt;job&gt;.log</code> and open through Dufs with the panel session.
        </p>
      </Card>

      <FormModal
        open={addOpen()}
        title="Add cron job"
        fields={cronFields}
        initial={{ enabled: true }}
        submitLabel="Add job"
        submitIcon={<PlusIcon class="btn-icon" />}
        onSubmit={createJob}
        onClose={() => setAddOpen(false)}
      />
      <FormModal
        open={editing() !== null}
        title={`Edit cron job #${editing()?.id ?? ""}`}
        fields={cronFields}
        initial={
          editing()
            ? {
                schedule: editing()!.schedule,
                command: editing()!.command,
                enabled: editing()!.enabled,
                timeout_seconds: editing()!.timeout_seconds,
                memory_mb: editing()!.memory_mb,
              }
            : {}
        }
        onSubmit={updateJob}
        onClose={() => setEditing(null)}
      />
      <ConfirmDialog
        open={removing() !== null}
        title="Remove cron job"
        message={`Remove cron job #${removing()?.id ?? ""} (${removing()?.schedule ?? ""})?`}
        confirmLabel="Remove job"
        danger
        onConfirm={removeJob}
        onClose={() => setRemoving(null)}
      />
    </div>
  );
}
