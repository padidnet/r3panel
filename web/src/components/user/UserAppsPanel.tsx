import { For, Show, createResource, createSignal } from "solid-js";
import { Button } from "../ui/Button";
import { ConfirmDialog } from "../ui/ConfirmDialog";
import { Badge, Card, ErrorBanner } from "../ui/Feedback";
import { DataTable, type Column } from "../ui/DataTable";
import { FormModal, type FieldSpec } from "../ui/FormModal";
import { Modal } from "../ui/Modal";
import { PlusIcon } from "../ui/Icons";
import { toast } from "../ui/Toast";
import { api, apiErrorMessage } from "../../lib/api";
import { formatDate } from "../../lib/format";
import type { App, AppLogs, User } from "../../lib/types";

const appFields: FieldSpec[] = [
  { name: "name", label: "Name", required: true, placeholder: "bot", hint: "Lowercase slug unique per account." },
  {
    name: "runtime",
    label: "Runtime",
    type: "select",
    required: true,
    defaultValue: "python",
    options: [
      { label: "Python", value: "python" },
      { label: "Node.js", value: "node" },
      { label: "Lua", value: "lua" },
      { label: "Binary", value: "binary" },
      { label: "Custom", value: "custom" },
    ],
  },
  { name: "working_dir", label: "Working dir", defaultValue: ".", hint: "Relative to the user's home." },
  { name: "command", label: "Command", type: "textarea", required: true, placeholder: "python3 app.py", hint: "Executed directly without a shell; paths must stay under the home or approved system prefixes." },
  { name: "env_json", label: "Env vars (JSON object)", type: "textarea", defaultValue: "{}", placeholder: '{"TOKEN":"..."}' },
  { name: "port", label: "Expose Web Port (1024-65535)", type: "number", min: 1024, max: 65535, nullable: true, hint: "Leave blank for a background worker/bot." },
  { name: "autostart", label: "Autostart with the user slice", type: "checkbox", defaultValue: true },
  { name: "enabled", label: "Enabled", type: "checkbox", defaultValue: true },
];

export function UserAppsPanel(props: { user: User }) {
  const [apps, appsActions] = createResource(() => props.user.id, (id) =>
    api.get<App[]>(`/v1/users/${id}/apps`),
  );
  const [addOpen, setAddOpen] = createSignal(false);
  const [editing, setEditing] = createSignal<App | null>(null);
  const [removing, setRemoving] = createSignal<App | null>(null);
  const [logs, setLogs] = createSignal<{ app: App; data: AppLogs } | null>(null);

  async function saveApp(values: Record<string, unknown>): Promise<void> {
    const target = editing();
    if (target) {
      await api.patch<App>(`/v1/users/${props.user.id}/apps/${target.id}`, values);
      toast.success(`App ${target.name} updated`);
      setEditing(null);
    } else {
      await api.post<App>(`/v1/users/${props.user.id}/apps`, values);
      toast.success(`App ${values.name} created`);
      setAddOpen(false);
    }
    await appsActions.refetch();
  }

  async function appAction(app: App, action: "start" | "stop" | "restart"): Promise<void> {
    try {
      await api.post<App>(`/v1/users/${props.user.id}/apps/${app.id}/actions`, { action });
      toast.success(`App ${app.name}: ${action} queued`);
      await appsActions.refetch();
    } catch (failure) {
      toast.error(apiErrorMessage(failure));
    }
  }

  async function showLogs(app: App): Promise<void> {
    try {
      const data = await api.get<AppLogs>(`/v1/users/${props.user.id}/apps/${app.id}/logs`);
      setLogs({ app, data });
    } catch (failure) {
      toast.error(apiErrorMessage(failure));
    }
  }

  async function removeApp(): Promise<void> {
    const target = removing();
    if (!target) return;
    await api.delete(`/v1/users/${props.user.id}/apps/${target.id}`);
    toast.success(`App ${target.name} removed`);
    setRemoving(null);
    await appsActions.refetch();
  }

  const columns: Column<App>[] = [
    { header: "Name", render: (app) => <strong>{app.name}</strong> },
    { header: "Runtime", render: (app) => <Badge tone="neutral">{app.runtime}</Badge> },
    { header: "Command", render: (app) => <code class="mono command-cell">{app.command}</code> },
    { header: "Working dir", render: (app) => <code class="mono">{app.working_dir}</code> },
    { header: "Port", render: (app) => (app.port === null ? "worker" : <code class="mono">{app.port}</code>) },
    {
      header: "Status",
      render: (app) => (
        <span class="inline-badges">
          <Badge tone={app.enabled ? "good" : "neutral"}>{app.enabled ? "enabled" : "stopped"}</Badge>
          <Show when={app.autostart}><Badge tone="neutral">autostart</Badge></Show>
        </span>
      ),
    },
    { header: "Updated", render: (app) => formatDate(app.updated_at) },
    {
      header: "",
      render: (app) => (
        <span class="row-actions">
          <Button type="button" size="sm" variant="secondary" onClick={() => void appAction(app, "start")}>Start</Button>
          <Button type="button" size="sm" variant="secondary" onClick={() => void appAction(app, "stop")}>Stop</Button>
          <Button type="button" size="sm" variant="secondary" onClick={() => void appAction(app, "restart")}>Restart</Button>
          <Button type="button" size="sm" variant="secondary" onClick={() => void showLogs(app)}>Logs</Button>
          <Button type="button" size="sm" variant="secondary" onClick={() => setEditing(app)}>Edit</Button>
          <Button type="button" size="sm" variant="danger" onClick={() => setRemoving(app)}>Delete</Button>
        </span>
      ),
    },
  ];

  const initialFor = (app: App | null) =>
    app
      ? {
          name: app.name,
          runtime: app.runtime,
          working_dir: app.working_dir,
          command: app.command,
          env_json: app.env_json,
          port: app.port === null ? "" : String(app.port),
          autostart: app.autostart,
          enabled: app.enabled,
        }
      : { runtime: "python", working_dir: ".", env_json: "{}", autostart: true, enabled: true };

  return (
    <div class="stack">
      <Card
        title="Apps"
        subtitle="Long-running Python, Node.js, Lua or compiled processes run inside the user's slice and network namespace."
        actions={
          <Button type="button" variant="primary" size="sm" icon={<PlusIcon class="btn-icon" />} onClick={() => setAddOpen(true)}>
            Add app
          </Button>
        }
      >
        <Show when={apps.error}>
          <ErrorBanner message={apiErrorMessage(apps.error)} />
        </Show>
        <Show when={apps()} fallback={<div class="loading">Loading apps…</div>}>
          <DataTable columns={columns} rows={apps() ?? []} empty="No apps configured." />
        </Show>
        <p class="hint">
          Commands run directly via systemd ExecStart (no shell). Logs are written to <code class="mono">logs/apps/&lt;app&gt;.log</code>.
        </p>
      </Card>

      <FormModal
        open={addOpen() || editing() !== null}
        title={editing() ? `Edit app ${editing()!.name}` : "Add app"}
        fields={appFields}
        initial={initialFor(editing())}
        submitLabel={editing() ? "Save changes" : "Create app"}
        submitIcon={editing() ? undefined : <PlusIcon class="btn-icon" />}
        onSubmit={saveApp}
        onClose={() => {
          setAddOpen(false);
          setEditing(null);
        }}
      />

      <ConfirmDialog
        open={removing() !== null}
        title="Delete app"
        message={`Delete app ${removing()?.name ?? ""}? Units, environment files and log path for this app will be removed.`}
        confirmLabel="Delete app"
        danger
        onConfirm={removeApp}
        onClose={() => setRemoving(null)}
      />

      <Modal open={logs() !== null} title={`Logs · ${logs()?.app.name ?? ""}`} onClose={() => setLogs(null)}>
        <p class="hint"><code class="mono">{logs()?.data.path}</code></p>
        <Show when={(logs()?.data.lines.length ?? 0) === 0}>
          <p class="hint">No log lines yet.</p>
        </Show>
        <For each={logs()?.data.lines ?? []}>
          {(line) => <pre class="log-line">{line}</pre>}
        </For>
      </Modal>
    </div>
  );
}
