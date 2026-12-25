import { A } from "@solidjs/router";
import { Show, createMemo, createResource, createSignal } from "solid-js";
import { Button } from "../components/ui/Button";
import { Badge, Card, ErrorBanner, PageHeader } from "../components/ui/Feedback";
import { DataTable, type Column } from "../components/ui/DataTable";
import { Field, TextInput } from "../components/ui/Inputs";
import { FormModal, type FieldSpec } from "../components/ui/FormModal";
import { toast } from "../components/ui/Toast";
import { api, apiErrorMessage } from "../lib/api";
import { stateTone } from "../lib/format";
import { isRoot } from "../lib/session";
import { useRole } from "../lib/role";
import { PlusIcon } from "../components/ui/Icons";
import type { User } from "../lib/types";

const createFields: FieldSpec[] = [
  { name: "username", label: "Username", required: true, placeholder: "shop" },
  { name: "password", label: "Initial password", type: "password", required: true },
  {
    name: "allow_weak_password",
    label: "Allow weak password",
    type: "checkbox",
    hint: "Bypass the 12-character minimum for this new user (unsafe; explicit override).",
  },
  { name: "display_name", label: "Display name", placeholder: "Shop Inc" },
  { name: "email", label: "Email", placeholder: "user@example.com" },
  {
    name: "role",
    label: "Role",
    type: "select",
    options: [
      { label: "User", value: "user" },
      { label: "Root administrator", value: "root" },
    ],
    defaultValue: "user",
  },
  { name: "php", label: "Default PHP", placeholder: "8.2" },
  { name: "package_id", label: "Package id", type: "number", min: 1, nullable: true },
  { name: "quota_mb", label: "Quota (MiB)", type: "number", min: 0, hint: "0 means unlimited" },
  { name: "quota_inodes", label: "Inode quota", type: "number", min: 0 },
  { name: "bandwidth_mb", label: "Monthly bandwidth (MiB)", type: "number", min: 0 },
  { name: "max_domains", label: "Max domains", type: "number", min: 0 },
  { name: "max_databases", label: "Max databases", type: "number", min: 0 },
  { name: "max_ssh_keys", label: "Max SSH keys", type: "number", min: 0 },
  { name: "max_cron_jobs", label: "Max cron jobs", type: "number", min: 0 },
];

export function UsersPage() {
  const role = useRole();
  const [users, usersActions] = createResource(() => api.get<User[]>("/v1/users"));
  const [search, setSearch] = createSignal("");
  const [addOpen, setAddOpen] = createSignal(false);

  const filtered = createMemo(() => {
    const query = search().trim().toLowerCase();
    const rows = users() ?? [];
    if (!query) return rows;
    return rows.filter((user) =>
      [String(user.id), user.username, user.display_name, user.email, user.role, user.state]
        .some((value) => value.toLowerCase().includes(query)),
    );
  });

  const columns: Column<User>[] = [
    { header: "ID", render: (user) => <code class="mono">{user.id}</code> },
    {
      header: "Username",
      render: (user) => <A href={role.href(`/users/${user.id}`)} class="link-strong">{user.username}</A>,
    },
    { header: "Display name", render: (user) => user.display_name || "—" },
    { header: "Email", render: (user) => user.email || "—" },
    { header: "Role", render: (user) => <Badge tone={user.role === "root" ? "info" : "neutral"}>{user.role}</Badge> },
    {
      header: "State",
      render: (user) => (
        <span class="inline-badges">
          <Badge tone={stateTone(user.state)}>{user.state}</Badge>
          <Show when={user.disabled}><Badge tone="danger">disabled</Badge></Show>
        </span>
      ),
    },
    { header: "PHP", render: (user) => user.php || "—" },
    { header: "Package", render: (user) => user.package_id === null ? "—" : `#${user.package_id}` },
    {
      header: "",
      render: (user) => <A href={role.href(`/users/${user.id}`)} class="link-action">Manage</A>,
    },
  ];

  async function createUser(values: Record<string, unknown>): Promise<void> {
    await api.post<User>("/v1/users", values, { idempotencyKey: crypto.randomUUID() });
    toast.success("User created; helper reconciliation queued");
    setAddOpen(false);
    await usersActions.refetch();
  }

  if (!isRoot()) {
    return (
      <div class="stack">
        <ErrorBanner message="Only root administrators can list hosting users." />
      </div>
    );
  }

  return (
    <div class="stack">
      <PageHeader
        title="Users"
        subtitle="One hosting account per Unix user, tree, database prefix and web identity."
        actions={
          <Button type="button" variant="primary" icon={<PlusIcon class="btn-icon" />} onClick={() => setAddOpen(true)}>
            Add user
          </Button>
        }
      />
      <Card>
        <div class="toolbar">
          <Field label="Filter">
            <TextInput
              value={search()}
              placeholder="Search username, email, id, role or state"
              onInput={(event) => setSearch(event.currentTarget.value)}
            />
          </Field>
          <Button type="button" variant="secondary" size="sm" onClick={() => void usersActions.refetch()}>
            Refresh
          </Button>
        </div>
        <Show when={users.error}>
          <ErrorBanner message={apiErrorMessage(users.error)} />
        </Show>
        <Show when={users.loading && !users()}>
          <div class="loading">Loading users…</div>
        </Show>
        <Show when={users()}>
          <DataTable columns={columns} rows={filtered()} empty="No hosting users match." />
        </Show>
      </Card>
      <FormModal
        open={addOpen()}
        title="Add hosting user"
        description="Creates the panel account and queues the system user, home, database account, SSH and cron state."
        fields={createFields}
        initial={{ role: "user" }}
        submitLabel="Create user"
        submitIcon={<PlusIcon class="btn-icon" />}
        onSubmit={createUser}
        onClose={() => setAddOpen(false)}
      />
    </div>
  );
}
