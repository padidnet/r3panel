import { Show, createResource, createSignal } from "solid-js";
import { Button } from "../ui/Button";
import { ConfirmDialog } from "../ui/ConfirmDialog";
import { Badge, Card, ErrorBanner, KeyValue, KeyValueGrid } from "../ui/Feedback";
import { FormModal, type FieldSpec } from "../ui/FormModal";
import { toast } from "../ui/Toast";
import { ApiError, api, apiErrorMessage } from "../../lib/api";
import { formatDate, stateTone } from "../../lib/format";
import type { RenameJob, User } from "../../lib/types";

const renameFields: FieldSpec[] = [
  {
    name: "new_username",
    label: "New username",
    required: true,
    hint: "Lowercase letters, digits and underscores; backups and rollback are managed by the helper.",
    placeholder: "new_name",
  },
];

const passwordFields: FieldSpec[] = [
  { name: "password", label: "New password", type: "password", required: true },
];

const displayFields: FieldSpec[] = [
  { name: "display_name", label: "Display name", allowEmpty: true, hint: "Optional human label; clear it to remove." },
];

const emailFields: FieldSpec[] = [
  {
    name: "email",
    label: "Email address",
    allowEmpty: true,
    placeholder: "user@example.com",
    hint: "Optional address used for Gravatar and future account recovery; clear it to remove.",
  },
];

const suspendFields: FieldSpec[] = [
  {
    name: "reason",
    label: "Reason",
    allowEmpty: true,
    placeholder: "Suspended by operator",
    hint: "Optional reason stored in the audit log and shown to the user after resume.",
  },
];

const roleFields: FieldSpec[] = [
  {
    name: "role",
    label: "Role",
    type: "select",
    required: true,
    options: [
      { label: "User", value: "user" },
      { label: "Root administrator", value: "root" },
    ],
  },
];

export function UserAccountPanel(props: {
  user: User;
  admin?: boolean;
  onChanged: () => Promise<void> | void;
  onDeleted?: () => void;
}) {
  const admin = () => props.admin === true;
  const suspended = () => props.user.state === "suspended";
  const lifecycleVisible = () => !["suspended", "deleting", "deleted"].includes(props.user.state);
  const [renameJob, renameActions] = createResource(
    () => (admin() ? props.user.id : null),
    async (id) => {
      try {
        return await api.get<RenameJob>(`/v1/users/${id}/rename`);
      } catch (failure) {
        if (failure instanceof ApiError && failure.status === 404) return null;
        throw failure;
      }
    },
  );
  const [confirmDelete, setConfirmDelete] = createSignal(false);
  const [showPassword, setShowPassword] = createSignal(false);
  const [showDisplay, setShowDisplay] = createSignal(false);
  const [showEmail, setShowEmail] = createSignal(false);
  const [showRole, setShowRole] = createSignal(false);
  const [showRename, setShowRename] = createSignal(false);
  const [showSuspend, setShowSuspend] = createSignal(false);

  async function reloadAll(): Promise<void> {
    await props.onChanged();
    if (admin()) await renameActions.refetch();
  }

  async function lifecycle(action: "start" | "stop"): Promise<void> {
    try {
      await api.post(`/v1/users/${props.user.id}/actions`, { action });
      toast.success(`${action === "start" ? "Start" : "Stop"} requested for ${props.user.username}`);
      await reloadAll();
    } catch (failure) {
      toast.error(apiErrorMessage(failure));
    }
  }

  async function suspendUser(values: Record<string, unknown>): Promise<void> {
    await api.post(`/v1/users/${props.user.id}/actions`, {
      action: "suspend",
      reason: String(values.reason ?? ""),
    });
    toast.success(`Suspend requested for ${props.user.username}`);
    setShowSuspend(false);
    await reloadAll();
  }

  async function resumeUser(): Promise<void> {
    try {
      await api.post(`/v1/users/${props.user.id}/actions`, { action: "resume" });
      toast.success(`Resume requested for ${props.user.username}`);
      await reloadAll();
    } catch (failure) {
      toast.error(apiErrorMessage(failure));
    }
  }

  async function deleteUser(): Promise<void> {
    await api.post(`/v1/users/${props.user.id}/actions`, { action: "delete", confirm: true });
    toast.success(`Delete requested for ${props.user.username}`);
    props.onDeleted?.();
  }

  async function toggleDisabled(): Promise<void> {
    try {
      await api.patch(`/v1/users/${props.user.id}`, { disabled: !props.user.disabled });
      toast.success(props.user.disabled ? "User enabled" : "User disabled");
      await reloadAll();
    } catch (failure) {
      toast.error(apiErrorMessage(failure));
    }
  }

  async function saveDisplay(values: Record<string, unknown>): Promise<void> {
    await api.patch(`/v1/users/${props.user.id}`, { display_name: values.display_name ?? "" });
    toast.success("Display name updated");
    await reloadAll();
  }

  async function saveEmail(values: Record<string, unknown>): Promise<void> {
    await api.patch(`/v1/users/${props.user.id}`, { email: values.email ?? "" });
    toast.success("Email updated");
    await reloadAll();
  }

  async function saveRole(values: Record<string, unknown>): Promise<void> {
    await api.patch(`/v1/users/${props.user.id}`, { role: values.role });
    toast.success("Role updated");
    await reloadAll();
  }

  async function savePassword(values: Record<string, unknown>): Promise<void> {
    await api.patch(`/v1/users/${props.user.id}`, { password: values.password });
    toast.success("Password updated and OS sync queued");
    await reloadAll();
  }

  async function renameUser(values: Record<string, unknown>): Promise<void> {
    await api.post(`/v1/users/${props.user.id}/rename`, {
      new_username: values.new_username,
      confirm: true,
    });
    toast.success("Rename maintenance job queued");
    await reloadAll();
  }

  return (
    <div class="stack">
      <Card
        title="Profile"
        subtitle="Panel identity, OS account and lifecycle state."
        actions={
          <div class="row-actions">
            <Show when={lifecycleVisible()}>
              <Button type="button" size="sm" variant="secondary" onClick={() => void lifecycle("start")}>
                Start
              </Button>
              <Button type="button" size="sm" variant="secondary" onClick={() => void lifecycle("stop")}>
                Stop
              </Button>
            </Show>
            <Show when={admin()}>
              <Show
                when={suspended()}
                fallback={
                  <Button type="button" size="sm" variant="secondary" onClick={() => setShowSuspend(true)}>
                    Suspend
                  </Button>
                }
              >
                <Button type="button" size="sm" variant="primary" onClick={() => void resumeUser()}>
                  Resume
                </Button>
              </Show>
              <Button type="button" size="sm" variant="secondary" onClick={() => void toggleDisabled()}>
                {props.user.disabled ? "Enable" : "Disable"}
              </Button>
            </Show>
          </div>
        }
      >
        <Show when={suspended()}>
          <div class="notice">
            <strong>Suspended {props.user.suspended_at ? `since ${formatDate(props.user.suspended_at)}` : ""}</strong>
            <span>
              {props.user.suspended_reason || "No reason provided."} Resume the account to return it to the stopped state, then start it to restore service.
            </span>
          </div>
        </Show>
        <KeyValueGrid>
          <KeyValue label="ID"><code class="mono">{props.user.id}</code></KeyValue>
          <KeyValue label="Username"><code class="mono">{props.user.username}</code></KeyValue>
          <KeyValue label="Display name">{props.user.display_name || "—"}</KeyValue>
          <KeyValue label="Email">{props.user.email || "—"}</KeyValue>
          <KeyValue label="Role"><Badge tone={props.user.role === "root" ? "info" : "neutral"}>{props.user.role}</Badge></KeyValue>
          <KeyValue label="State">
            <span class="inline-badges">
              <Badge tone={stateTone(props.user.state)}>{props.user.state}</Badge>
              <Show when={props.user.disabled}><Badge tone="danger">disabled</Badge></Show>
            </span>
          </KeyValue>
          <Show when={props.user.suspended_at !== null}>
            <KeyValue label="Suspended">
              {formatDate(props.user.suspended_at)} · {props.user.suspended_reason || "no reason"}
            </KeyValue>
          </Show>
          <KeyValue label="Default PHP">{props.user.php}</KeyValue>
          <KeyValue label="Home"><code class="mono">{props.user.root}</code></KeyValue>
          <KeyValue label="Unix user"><code class="mono">{props.user.unix_user}</code></KeyValue>
          <KeyValue label="Database user"><code class="mono">{props.user.database_user}</code></KeyValue>
          <KeyValue label="Crontab"><code class="mono">{props.user.crontab}</code></KeyValue>
          <KeyValue label="Quota">{props.user.quota_mb} MiB · {props.user.quota_inodes} inodes</KeyValue>
          <KeyValue label="Package">{props.user.package_id === null ? "none" : `#${props.user.package_id}`}</KeyValue>
        </KeyValueGrid>
      </Card>

      <Show when={admin()}>
        <Card title="Account actions" subtitle="Changes are audited; helper-backed changes are queued.">
          <div class="action-grid">
            <Button type="button" variant="secondary" onClick={() => setShowDisplay(true)}>
              Edit display name
            </Button>
            <Button type="button" variant="secondary" onClick={() => setShowEmail(true)}>
              Edit email
            </Button>
            <Button type="button" variant="secondary" onClick={() => setShowRole(true)}>
              Change role
            </Button>
            <Button type="button" variant="secondary" onClick={() => setShowPassword(true)}>
              Set password
            </Button>
            <Button type="button" variant="secondary" onClick={() => setShowRename(true)}>
              Rename account
            </Button>
            <Button type="button" variant="secondary" onClick={() => void renameActions.refetch()}>
              Refresh rename status
            </Button>
            <Button type="button" variant="danger" onClick={() => setConfirmDelete(true)}>
              Delete user
            </Button>
          </div>
          <Show when={renameJob.error}>
            <ErrorBanner message={apiErrorMessage(renameJob.error)} />
          </Show>
          <Show when={renameJob()}>
            {(job) => (
              <div class="notice">
                <strong>Rename maintenance</strong>
                <span>
                  {job().old_username} → {job().new_username}{" "}
                  <Badge tone={stateTone(job().status)}>{job().status}</Badge>{" "}
                  <span class="muted">stage: {job().stage} · updated {formatDate(job().updated_at)}</span>
                </span>
                <Show when={job().error}>
                  <span class="text-danger">{job().error}</span>
                </Show>
              </div>
            )}
          </Show>
        </Card>
        <FormModal
          open={showDisplay()}
          title="Edit display name"
          fields={displayFields}
          initial={{ display_name: props.user.display_name }}
          onSubmit={saveDisplay}
          onClose={() => setShowDisplay(false)}
        />
        <FormModal
          open={showEmail()}
          title="Edit email"
          fields={emailFields}
          initial={{ email: props.user.email }}
          onSubmit={saveEmail}
          onClose={() => setShowEmail(false)}
        />
        <FormModal
          open={showRole()}
          title="Change role"
          fields={roleFields}
          initial={{ role: props.user.role }}
          onSubmit={saveRole}
          onClose={() => setShowRole(false)}
        />
        <FormModal
          open={showPassword()}
          title={`Set password for ${props.user.username}`}
          description="The password is handed to the root helper for the OS/SFTP account as well as the panel login."
          fields={passwordFields}
          onSubmit={savePassword}
          onClose={() => setShowPassword(false)}
        />
        <FormModal
          open={showSuspend()}
          title={`Suspend ${props.user.username}`}
          description="Suspension blocks web, cron, PHP, apps, SFTP/files, database grants and panel login until resumed."
          fields={suspendFields}
          submitLabel="Suspend account"
          danger
          onSubmit={suspendUser}
          onClose={() => setShowSuspend(false)}
        />
        <FormModal
          open={showRename()}
          title={`Rename ${props.user.username}`}
          description="Admin maintenance operation: the helper backs up state, changes the immutable username, and records rollback progress. All other mutations are rejected while active."
          fields={renameFields}
          onSubmit={renameUser}
          onClose={() => setShowRename(false)}
        />
        <ConfirmDialog
          open={confirmDelete()}
          title="Delete hosting user"
          message={`Queue deletion for ${props.user.username}? Web/cron are stopped immediately; data is retained for the configured retention window before purging.`}
          confirmLabel="Delete user"
          danger
          onConfirm={deleteUser}
          onClose={() => setConfirmDelete(false)}
        />
      </Show>
    </div>
  );
}
