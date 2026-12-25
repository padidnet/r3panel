import { Show, createResource, createSignal } from "solid-js";
import { Button } from "../ui/Button";
import { ConfirmDialog } from "../ui/ConfirmDialog";
import { Card, ErrorBanner } from "../ui/Feedback";
import { DataTable, type Column } from "../ui/DataTable";
import { FormModal, type FieldSpec } from "../ui/FormModal";
import { PlusIcon } from "../ui/Icons";
import { toast } from "../ui/Toast";
import { api, apiErrorMessage } from "../../lib/api";
import { formatDate } from "../../lib/format";
import type { User, UserKey } from "../../lib/types";

const keyFields: FieldSpec[] = [
  { name: "name", label: "Key name", required: true, placeholder: "laptop" },
  { name: "public_key", label: "Public key", type: "textarea", required: true, placeholder: "ssh-ed25519 AAAA... user@host" },
];

export function UserKeysPanel(props: { user: User }) {
  const [keys, keysActions] = createResource(() => props.user.id, (id) =>
    api.get<UserKey[]>(`/v1/users/${id}/keys`),
  );
  const [addOpen, setAddOpen] = createSignal(false);
  const [removing, setRemoving] = createSignal<UserKey | null>(null);

  async function addKey(values: Record<string, unknown>): Promise<void> {
    await api.post<UserKey>(`/v1/users/${props.user.id}/keys`, values);
    toast.success("SSH key added");
    setAddOpen(false);
    await keysActions.refetch();
  }

  async function removeKey(): Promise<void> {
    const target = removing();
    if (!target) return;
    await api.delete(`/v1/users/${props.user.id}/keys/${target.id}`);
    toast.success(`SSH key ${target.name} removed`);
    setRemoving(null);
    await keysActions.refetch();
  }

  const columns: Column<UserKey>[] = [
    { header: "ID", render: (key) => <code class="mono">{key.id}</code> },
    { header: "Name", render: (key) => <strong>{key.name}</strong> },
    { header: "Fingerprint", render: (key) => <code class="mono fingerprint">{key.fingerprint}</code> },
    { header: "Added", render: (key) => formatDate(key.created_at) },
    {
      header: "",
      render: (key) => (
        <Button type="button" size="sm" variant="danger" onClick={() => setRemoving(key)}>
          Remove
        </Button>
      ),
    },
  ];

  return (
    <div class="stack">
      <Card
        title="SSH keys"
        subtitle="Public keys are stored root-owned for SFTP access through sshd Match rules."
        actions={
          <Button type="button" variant="primary" size="sm" icon={<PlusIcon class="btn-icon" />} onClick={() => setAddOpen(true)}>
            Add SSH key
          </Button>
        }
      >
        <Show when={keys.error}>
          <ErrorBanner message={apiErrorMessage(keys.error)} />
        </Show>
        <Show when={keys()} fallback={<div class="loading">Loading SSH keys…</div>}>
          <DataTable columns={columns} rows={keys() ?? []} empty="No SSH keys added." />
        </Show>
      </Card>
      <FormModal
        open={addOpen()}
        title="Add SSH key"
        description="The key is synchronized into the root-owned authorized_keys file by the helper."
        fields={keyFields}
        submitLabel="Add key"
        submitIcon={<PlusIcon class="btn-icon" />}
        onSubmit={addKey}
        onClose={() => setAddOpen(false)}
      />
      <ConfirmDialog
        open={removing() !== null}
        title="Remove SSH key"
        message={`Remove SSH key ${removing()?.name ?? ""}? Existing sessions are not terminated automatically.`}
        confirmLabel="Remove key"
        danger
        onConfirm={removeKey}
        onClose={() => setRemoving(null)}
      />
    </div>
  );
}
