import { Show, createResource, createSignal } from "solid-js";
import { Button } from "../ui/Button";
import { ConfirmDialog } from "../ui/ConfirmDialog";
import { CopyField } from "../ui/CopyField";
import { Badge, Card, ErrorBanner, KeyValue, KeyValueGrid } from "../ui/Feedback";
import { DataTable, type Column } from "../ui/DataTable";
import { Field, Select, TextInput } from "../ui/Inputs";
import { FormModal, type FieldSpec } from "../ui/FormModal";
import { PlusIcon } from "../ui/Icons";
import { Modal } from "../ui/Modal";
import { toast } from "../ui/Toast";
import { api, apiErrorMessage } from "../../lib/api";
import { formatDate, stateTone } from "../../lib/format";
import type {
  DatabaseBackup,
  DatabaseCredentials,
  User,
  UserDatabase,
} from "../../lib/types";

const addFields: FieldSpec[] = [
  { name: "name", label: "Database suffix", required: true, placeholder: "shopdb", hint: "Stored as <username>_<suffix>." },
  { name: "password_user", label: "Create password user", type: "checkbox", hint: "Optional per-database password user in addition to unix_socket authentication." },
];

export function UserDatabasesPanel(props: { user: User }) {
  const [databases, databasesActions] = createResource(() => props.user.id, (id) =>
    api.get<UserDatabase[]>(`/v1/users/${id}/databases`),
  );
  const [addOpen, setAddOpen] = createSignal(false);
  const [removing, setRemoving] = createSignal<UserDatabase | null>(null);
  const [credentials, setCredentials] = createSignal<DatabaseCredentials | null>(null);
  const [backupsDb, setBackupsDb] = createSignal<UserDatabase | null>(null);
  const [rotating, setRotating] = createSignal<UserDatabase | null>(null);

  async function createDatabase(values: Record<string, unknown>): Promise<void> {
    await api.post<UserDatabase>(`/v1/users/${props.user.id}/databases`, values);
    toast.success("Database creation queued");
    setAddOpen(false);
    await databasesActions.refetch();
  }

  async function togglePasswordUser(database: UserDatabase): Promise<void> {
    try {
      await api.patch<UserDatabase>(
        `/v1/users/${props.user.id}/databases/${database.id}`,
        { password_user: !database.password_user },
      );
      toast.success(database.password_user ? "Password user disabled" : "Password user enabled");
      await databasesActions.refetch();
    } catch (failure) {
      toast.error(apiErrorMessage(failure));
    }
  }

  async function revealPassword(database: UserDatabase): Promise<void> {
    try {
      const result = await api.get<DatabaseCredentials>(
        `/v1/users/${props.user.id}/databases/${database.id}/password`,
      );
      setCredentials(result);
    } catch (failure) {
      toast.error(apiErrorMessage(failure));
    }
  }

  async function rotatePassword(): Promise<void> {
    const target = rotating();
    if (!target) return;
    const result = await api.post<DatabaseCredentials>(
      `/v1/users/${props.user.id}/databases/${target.id}/rotate`,
    );
    setCredentials(result);
    toast.success("Password rotated; helper grant update queued");
    await databasesActions.refetch();
  }

  async function removeDatabase(): Promise<void> {
    const target = removing();
    if (!target) return;
    await api.delete(`/v1/users/${props.user.id}/databases/${target.id}`);
    toast.success(`Database ${target.name} deletion queued`);
    setRemoving(null);
    await databasesActions.refetch();
  }

  const columns: Column<UserDatabase>[] = [
    { header: "ID", render: (db) => <code class="mono">{db.id}</code> },
    { header: "Database", render: (db) => <strong>{db.name}</strong> },
    { header: "State", render: (db) => <Badge tone={stateTone(db.state)}>{db.state}</Badge> },
    {
      header: "Password auth",
      render: (db) => (
        <Badge tone={db.password_user ? "info" : "neutral"}>
          {db.password_user ? `password v${db.password_version}` : "unix_socket only"}
        </Badge>
      ),
    },
    { header: "Rotated", render: (db) => formatDate(db.password_rotated_at) },
    { header: "Created", render: (db) => formatDate(db.created_at) },
    {
      header: "",
      render: (db) => (
        <span class="row-actions">
          <Button type="button" size="sm" variant="secondary" onClick={() => void togglePasswordUser(db)}>
            {db.password_user ? "Disable password" : "Enable password"}
          </Button>
          <Show when={db.password_user}>
            <Button type="button" size="sm" variant="secondary" onClick={() => void revealPassword(db)}>
              Reveal
            </Button>
            <Button type="button" size="sm" variant="secondary" onClick={() => setRotating(db)}>
              Rotate
            </Button>
          </Show>
          <Button type="button" size="sm" variant="secondary" onClick={() => setBackupsDb(db)}>
            Backups
          </Button>
          <Button type="button" size="sm" variant="danger" onClick={() => setRemoving(db)}>
            Delete
          </Button>
        </span>
      ),
    },
  ];

  return (
    <div class="stack">
      <Card
        title="Manage databases"
        subtitle={`Prefixed MariaDB databases owned by ${props.user.username}.`}
        actions={
          <Button type="button" variant="primary" size="sm" icon={<PlusIcon class="btn-icon" />} onClick={() => setAddOpen(true)}>
            Add database
          </Button>
        }
      >
        <Show when={databases.error}>
          <ErrorBanner message={apiErrorMessage(databases.error)} />
        </Show>
        <Show when={databases()} fallback={<div class="loading">Loading databases…</div>}>
          <DataTable columns={columns} rows={databases() ?? []} empty="No databases created." />
        </Show>
        <p class="hint">
          Use Adminer or the user's own PHP application to work with data. Backup entries are metadata records; the panel does not copy or restore database files.
        </p>
      </Card>

      <FormModal
        open={addOpen()}
        title="Add database"
        fields={addFields}
        initial={{ password_user: false }}
        submitLabel="Add database"
        submitIcon={<PlusIcon class="btn-icon" />}
        onSubmit={createDatabase}
        onClose={() => setAddOpen(false)}
      />
      <ConfirmDialog
        open={removing() !== null}
        title="Delete database"
        message={`Delete database ${removing()?.name ?? ""}? The helper drops the schema and revokes grants. This cannot be undone.`}
        confirmLabel="Delete database"
        danger
        onConfirm={removeDatabase}
        onClose={() => setRemoving(null)}
      />
      <ConfirmDialog
        open={rotating() !== null}
        title="Rotate database password"
        message={`Rotate the password user for ${rotating()?.name ?? ""}? The new secret is shown once and helper grant reconciliation is queued.`}
        confirmLabel="Rotate password"
        onConfirm={rotatePassword}
        onClose={() => setRotating(null)}
      />

      <Modal
        open={credentials() !== null}
        title="Database credentials"
        onClose={() => setCredentials(null)}
      >
        <Show when={credentials()}>
          {(creds) => (
            <div class="stack">
              <p class="notice">Store this secret now; it is shown only when revealed or rotated.</p>
              <KeyValueGrid>
                <KeyValue label="Username"><code class="mono">{creds().username}</code></KeyValue>
                <KeyValue label="Version">{creds().version}</KeyValue>
                <KeyValue label="Rotated">{formatDate(creds().rotated_at)}</KeyValue>
              </KeyValueGrid>
              <CopyField label="Password" value={creds().password} />
              <div class="modal-actions">
                <Button type="button" variant="secondary" onClick={() => setCredentials(null)}>
                  Close
                </Button>
              </div>
            </div>
          )}
        </Show>
      </Modal>

      <Modal
        open={backupsDb() !== null}
        title={`Backups: ${backupsDb()?.name ?? ""}`}
        onClose={() => setBackupsDb(null)}
        wide
      >
        <Show when={backupsDb()}>
          {(db) => <DatabaseBackupsContent userId={props.user.id} database={db()} />}
        </Show>
      </Modal>
    </div>
  );
}

function DatabaseBackupsContent(props: { userId: number; database: UserDatabase }) {
  const [backups, backupsActions] = createResource(() => props.database.id, (dbId) =>
    api.get<DatabaseBackup[]>(`/v1/users/${props.userId}/databases/${dbId}/backups`),
  );
  const [label, setLabel] = createSignal("");
  const [size, setSize] = createSignal("");
  const [checksum, setChecksum] = createSignal("");
  const [status, setStatus] = createSignal("recorded");
  const [error, setError] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  const [removing, setRemoving] = createSignal<DatabaseBackup | null>(null);

  async function addBackup(event: SubmitEvent): Promise<void> {
    event.preventDefault();
    if (!label().trim()) {
      setError("Label is required.");
      return;
    }
    setBusy(true);
    setError("");
    try {
      const payload: Record<string, unknown> = { label: label().trim(), status: status() };
      if (size().trim() !== "") {
        const parsed = Number(size());
        if (!Number.isFinite(parsed) || !Number.isInteger(parsed) || parsed < 0) {
          throw new Error("Size must be a non-negative whole number");
        }
        payload.size_bytes = parsed;
      }
      if (checksum().trim() !== "") payload.checksum_sha256 = checksum().trim();
      await api.post<DatabaseBackup>(
        `/v1/users/${props.userId}/databases/${props.database.id}/backups`,
        payload,
      );
      toast.success("Backup metadata recorded");
      setLabel("");
      setSize("");
      setChecksum("");
      setStatus("recorded");
      await backupsActions.refetch();
    } catch (failure) {
      setError(apiErrorMessage(failure));
    } finally {
      setBusy(false);
    }
  }

  async function removeBackup(): Promise<void> {
    const target = removing();
    if (!target) return;
    await api.delete(
      `/v1/users/${props.userId}/databases/${props.database.id}/backups/${target.id}`,
    );
    toast.success("Backup metadata removed");
    setRemoving(null);
    await backupsActions.refetch();
  }

  const columns: Column<DatabaseBackup>[] = [
    { header: "ID", render: (backup) => <code class="mono">{backup.id}</code> },
    { header: "Label", render: (backup) => <strong>{backup.label}</strong> },
    { header: "Status", render: (backup) => <Badge tone={stateTone(backup.status)}>{backup.status}</Badge> },
    { header: "Size", render: (backup) => backup.size_bytes.toLocaleString() },
    { header: "Checksum", render: (backup) => <code class="mono hash-cell">{backup.checksum_sha256 || "—"}</code> },
    { header: "Created", render: (backup) => formatDate(backup.created_at) },
    {
      header: "",
      render: (backup) => (
        <Button type="button" size="sm" variant="danger" onClick={() => setRemoving(backup)}>
          Remove
        </Button>
      ),
    },
  ];

  return (
    <div class="stack">
      <p class="hint">
        These records describe external user-run backups. The panel stores metadata only; it does not move, download or restore files.
      </p>
      <form class="inline-form" onSubmit={(event) => void addBackup(event)}>
        <Field label="Label" required>
          <TextInput value={label()} onInput={(event) => setLabel(event.currentTarget.value)} placeholder="nightly" />
        </Field>
        <Field label="Size (bytes)">
          <TextInput type="number" min="0" value={size()} onInput={(event) => setSize(event.currentTarget.value)} />
        </Field>
        <Field label="SHA-256 checksum">
          <TextInput value={checksum()} onInput={(event) => setChecksum(event.currentTarget.value)} placeholder="optional" />
        </Field>
        <Field label="Status">
          <Select value={status()} onChange={(event) => setStatus(event.currentTarget.value)}>
            <option value="recorded">recorded</option>
            <option value="verified">verified</option>
            <option value="failed">failed</option>
          </Select>
        </Field>
        <Button type="submit" variant="primary" loading={busy()} icon={<PlusIcon class="btn-icon" />}>Record backup</Button>
      </form>
      <Show when={error()}>
        <ErrorBanner message={error()} />
      </Show>
      <Show when={backups.error}>
        <ErrorBanner message={apiErrorMessage(backups.error)} />
      </Show>
      <Show when={backups()} fallback={<div class="loading">Loading backups…</div>}>
        <DataTable columns={columns} rows={backups() ?? []} empty="No backup metadata recorded." />
      </Show>
      <ConfirmDialog
        open={removing() !== null}
        title="Remove backup metadata"
        message={`Remove backup record ${removing()?.label ?? ""}? The external backup file (if any) is untouched.`}
        confirmLabel="Remove record"
        danger
        onConfirm={removeBackup}
        onClose={() => setRemoving(null)}
      />
    </div>
  );
}
