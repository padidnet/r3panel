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
import { formatBytes, formatDate, stateTone } from "../../lib/format";
import type { App, AppDiagnostics, AppLogs, User } from "../../lib/types";

type AppActionName = "start" | "stop" | "restart" | "deploy";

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
      { label: "PHP", value: "php" },
      { label: "Binary", value: "binary" },
      { label: "Custom", value: "custom" },
    ],
  },
  { name: "working_dir", label: "Working dir", defaultValue: ".", hint: "Relative to the user's home." },
  { name: "command", label: "Command", type: "textarea", required: true, placeholder: "php worker.php", hint: "Executed directly without a shell; PHP apps use the account's configured PHP CLI and Composer deploys run in this working directory." },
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
  const [diagnostics, setDiagnostics] = createSignal<{ app: App; data: AppDiagnostics } | null>(null);
  const [diagnosticsError, setDiagnosticsError] = createSignal("");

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

  async function appAction(app: App, action: AppActionName): Promise<void> {
    try {
      await api.post<App>(`/v1/users/${props.user.id}/apps/${app.id}/actions`, { action });
      toast.success(
        action === "deploy" ? `App ${app.name}: Composer deploy queued` : `App ${app.name}: ${action} queued`,
      );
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

  async function showDiagnostics(app: App): Promise<void> {
    setDiagnosticsError("");
    try {
      const data = await api.get<AppDiagnostics>(`/v1/users/${props.user.id}/apps/${app.id}/diagnostics`);
      setDiagnostics({ app, data });
    } catch (failure) {
      const message = apiErrorMessage(failure);
      if (diagnostics()?.app.id === app.id) {
        setDiagnosticsError(message);
      } else {
        toast.error(message);
      }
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
          <Show when={app.runtime === "php"}>
            <Button type="button" size="sm" variant="secondary" onClick={() => void appAction(app, "deploy")}>Deploy</Button>
          </Show>
          <Button type="button" size="sm" variant="secondary" onClick={() => void showDiagnostics(app)}>Diagnostics</Button>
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
        subtitle="Long-running Python, Node.js, Lua, PHP or compiled processes run inside the user's slice and network namespace."
        actions={
          <Button type="button" variant="primary" size="sm" icon={<PlusIcon class="btn-icon" />} onClick={() => setAddOpen(true)}>
            Add app
          </Button>
        }
      >
        <div class="notice" role="note">
          <strong>App hosting is shared-kernel tenant code, not a container or VM.</strong>
          <span>
            Python, Node.js, Lua, PHP workers, binaries and custom commands run as this account on the host kernel
            (no CageFS/gVisor/Firecracker isolation). Enable apps only for trusted customers unless you provide
            external sandboxing; use isolated PHP mode, resource slices and disk quotas for defense in depth.
          </span>
        </div>
        <Show when={apps.error}>
          <ErrorBanner message={apiErrorMessage(apps.error)} />
        </Show>
        <Show when={apps()} fallback={<div class="loading">Loading apps…</div>}>
          <DataTable columns={columns} rows={apps() ?? []} empty="No apps configured." />
        </Show>
        <p class="hint">
          Commands run directly via systemd ExecStart (no shell); PHP apps resolve <code class="mono">php</code> to the account's configured CLI. Deploy runs Composer install in the app working directory as the tenant. Logs are captured by the root helper in the protected app log directory; enabling apps does not isolate tenant code from the host kernel.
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

      <Modal
        open={diagnostics() !== null}
        title={`Diagnostics · ${diagnostics()?.app.name ?? ""}`}
        onClose={() => { setDiagnostics(null); setDiagnosticsError(""); }}
        size="lg"
      >
        <Show when={diagnosticsError()}>
          <ErrorBanner message={diagnosticsError()} />
        </Show>
        <Show when={diagnostics()}>
          {(current) => (
            <div class="stack">
              <div class="modal-actions">
                <Button
                  type="button"
                  size="sm"
                  variant="secondary"
                  onClick={() => void showDiagnostics(current().app)}
                >
                  Refresh
                </Button>
              </div>
              <dl class="key-value-grid">
                <div class="key-value">
                  <dt>Health</dt>
                  <dd>
                    <Badge tone={current().data.healthy ? "good" : stateTone(current().data.status.state)}>
                      {current().data.healthy ? "healthy" : current().data.status.state}
                    </Badge>
                  </dd>
                </div>
                <div class="key-value"><dt>State</dt><dd>{current().data.status.state} / {current().data.status.sub_state || "—"}</dd></div>
                <div class="key-value"><dt>PID</dt><dd>{current().data.status.pid || "—"}</dd></div>
                <div class="key-value"><dt>Restarts</dt><dd>{current().data.status.restarts}</dd></div>
                <div class="key-value"><dt>Restart policy</dt><dd>{current().data.restart_policy}, backoff {current().data.restart_sec}s</dd></div>
                <div class="key-value"><dt>Result</dt><dd>{current().data.status.result || "—"} (exit {current().data.status.exit_code})</dd></div>
                <div class="key-value"><dt>Memory</dt><dd>{formatBytes(current().data.status.memory_bytes)}</dd></div>
                <div class="key-value"><dt>Tasks</dt><dd>{current().data.status.tasks}</dd></div>
                <div class="key-value"><dt>Sampled</dt><dd>{current().data.status.updated_at > 0 ? formatDate(current().data.status.updated_at) : "Not sampled yet"}</dd></div>
              </dl>
              <Show when={current().data.status.last_error}>
                <ErrorBanner message={current().data.status.last_error} />
              </Show>
              <Show when={current().data.latest_deployment}>
                {(job) => (
                  <div class="stack">
                    <h3>Latest Composer deploy</h3>
                    <dl class="key-value-grid">
                      <div class="key-value">
                        <dt>Status</dt>
                        <dd>
                          <Badge tone={stateTone(job().status)}>{job().status}</Badge>
                          <span class="hint"> · {job().stage || "—"}</span>
                        </dd>
                      </div>
                      <div class="key-value"><dt>Requested</dt><dd>{formatDate(job().requested_at)}</dd></div>
                      <div class="key-value"><dt>Finished</dt><dd>{formatDate(job().finished_at)}</dd></div>
                    </dl>
                    <Show when={job().error}>
                      <ErrorBanner message={job().error} />
                    </Show>
                    <Show when={job().output}>
                      <pre class="log-line">{job().output}</pre>
                    </Show>
                  </div>
                )}
              </Show>
              <div class="stack">
                <h3>Log tail</h3>
                <p class="hint"><code class="mono">{current().data.log_path}</code></p>
                <Show when={current().data.log_lines.length === 0}>
                  <p class="hint">No log lines yet.</p>
                </Show>
                <For each={current().data.log_lines}>
                  {(line) => <pre class="log-line">{line}</pre>}
                </For>
              </div>
            </div>
          )}
        </Show>
      </Modal>
    </div>
  );
}
