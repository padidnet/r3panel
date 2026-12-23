import { Show, createResource, createSignal } from "solid-js";
import { Button } from "../ui/Button";
import { ConfirmDialog } from "../ui/ConfirmDialog";
import { Badge, Card, ErrorBanner, KeyValue, KeyValueGrid } from "../ui/Feedback";
import { FormModal, type FieldSpec } from "../ui/FormModal";
import { toast } from "../ui/Toast";
import { ApiError, api, apiErrorMessage } from "../../lib/api";
import { formatDate, stateTone } from "../../lib/format";
import { isRoot } from "../../lib/session";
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

const selfPasswordFields: FieldSpec[] = [
  { name: "current_password", label: "Current password", type: "password", required: true },
  { name: "new_password", label: "New password", type: "password", required: true },
];

const displayFields: FieldSpec[] = [
  { name: "display_name", label: "Display name", allowEmpty: true, hint: "Optional human label; clear it to remove." },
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
  isSelf: boolean;
  onChanged: () => Promise<void> | void;
  onDeleted?: () => void;
}) {
  const root = () => isRoot();
  const [renameJob, renameActions] = createResource(
    () => (root() ? props.user.id : null),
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
  const [showSelfPassword, setShowSelfPassword] = createSignal(false);
  const [showDisplay, setShowDisplay] = createSignal(false);
  const [showRole, setShowRole] = createSignal(false);
  const [showRename, setShowRename] = createSignal(false);

  async function reloadAll(): Promise<void> {
    await props.onChanged();
    if (root()) await renameActions.refetch();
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

  async function saveSelfPassword(values: Record<string, unknown>): Promise<void> {
    await api.post("/v1/auth/password", {
      current_password: values.current_password,
      new_password: values.new_password,
    });
    toast.success("Password changed; other sessions were revoked");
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
        title="Account"
        subtitle="Panel identity, OS account and lifecycle state."
        actions={
          <div class="row-actions">
            <Button type="button" size="sm" variant="secondary" onClick={() => void lifecycle("start")}>
              Start
            </Button>
            <Button type="button" size="sm" variant="secondary" onClick={() => void lifecycle("stop")}>
              Stop
            </Button>
            <Show when={root()}>
              <Button type="button" size="sm" variant="secondary" onClick={() => void toggleDisabled()}>
                {props.user.disabled ? "Enable" : "Disable"}
              </Button>
            </Show>
          </div>
        }
      >
        <KeyValueGrid>
          <KeyValue label="ID"><code class="mono">{props.user.id}</code></KeyValue>
          <KeyValue label="Username"><code class="mono">{props.user.username}</code></KeyValue>
          <KeyValue label="Display name">{props.user.display_name || "—"}</KeyValue>
          <KeyValue label="Role"><Badge tone={props.user.role === "root" ? "info" : "neutral"}>{props.user.role}</Badge></KeyValue>
          <KeyValue label="State">
            <span class="inline-badges">
              <Badge tone={stateTone(props.user.state)}>{props.user.state}</Badge>
              <Show when={props.user.disabled}><Badge tone="danger">disabled</Badge></Show>
            </span>
          </KeyValue>
          <KeyValue label="Default PHP">{props.user.php}</KeyValue>
          <KeyValue label="Home"><code class="mono">{props.user.root}</code></KeyValue>
          <KeyValue label="Unix user"><code class="mono">{props.user.unix_user}</code></KeyValue>
          <KeyValue label="Database user"><code class="mono">{props.user.database_user}</code></KeyValue>
          <KeyValue label="Crontab"><code class="mono">{props.user.crontab}</code></KeyValue>
          <KeyValue label="Quota">{props.user.quota_mb} MiB · {props.user.quota_inodes} inodes</KeyValue>
          <KeyValue label="Package">{props.user.package_id === null ? "none" : `#${props.user.package_id}`}</KeyValue>
        </KeyValueGrid>
      </Card>

      <Card title="Account actions" subtitle="Changes are audited; helper-backed changes are queued.">
        <div class="action-grid">
          <Show when={root()}>
            <Button type="button" variant="secondary" onClick={() => setShowDisplay(true)}>
              Edit display name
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
          </Show>
          <Show when={props.isSelf}>
            <Button type="button" variant="secondary" onClick={() => setShowSelfPassword(true)}>
              Change my password
            </Button>
          </Show>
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
        open={showSelfPassword()}
        title="Change password"
        description="Requires the current password; other sessions are revoked."
        fields={selfPasswordFields}
        onSubmit={saveSelfPassword}
        onClose={() => setShowSelfPassword(false)}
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
    </div>
  );
}
