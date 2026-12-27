import { Show, createResource, createSignal } from "solid-js";
import { Button } from "../components/ui/Button";
import { ConfirmDialog } from "../components/ui/ConfirmDialog";
import { Card, ErrorBanner, PageHeader } from "../components/ui/Feedback";
import { DataTable, type Column } from "../components/ui/DataTable";
import { FormModal, type FieldSpec } from "../components/ui/FormModal";
import { toast } from "../components/ui/Toast";
import { api, apiErrorMessage } from "../lib/api";
import { isRoot } from "../lib/session";
import { PlusIcon } from "../components/ui/Icons";
import type { Package } from "../lib/types";

const packageFields: FieldSpec[] = [
  { name: "name", label: "Name", required: true, placeholder: "starter" },
  { name: "default_php", label: "Default PHP", required: true, placeholder: "8.2" },
  { name: "quota_mb", label: "Quota (MiB)", type: "number", min: 0, hint: "0 means unlimited" },
  { name: "quota_inodes", label: "Inode quota", type: "number", min: 0 },
  { name: "bandwidth_mb", label: "Monthly bandwidth (MiB)", type: "number", min: 0 },
  { name: "cpu_quota_percent", label: "CPU quota (%)", type: "number", min: 0, max: 10000 },
  { name: "memory_limit_mb", label: "Memory limit (MiB)", type: "number", min: 0 },
  { name: "io_weight", label: "IO weight", type: "number", min: 0, max: 10000 },
  { name: "max_processes", label: "Max processes", type: "number", min: 0 },
  { name: "bandwidth_rate_kbps", label: "HTTP rate cap (KiB/s)", type: "number", min: 0, max: 1000000 },
  { name: "max_domains", label: "Max domains", type: "number", min: 0 },
  { name: "max_databases", label: "Max databases", type: "number", min: 0 },
  { name: "max_ssh_keys", label: "Max SSH keys", type: "number", min: 0 },
  { name: "max_cron_jobs", label: "Max cron jobs", type: "number", min: 0 },
  { name: "max_apps", label: "Max apps", type: "number", min: 0, hint: "0 disables app hosting" },
  { name: "sftp_enabled", label: "SFTP enabled", type: "checkbox", defaultValue: true },
  { name: "webdav_enabled", label: "WebDAV enabled", type: "checkbox", defaultValue: true },
  { name: "ssh_shell_enabled", label: "SSH shell enabled", type: "checkbox", hint: "Requires SFTP enabled" },
  { name: "php_enabled", label: "PHP enabled", type: "checkbox", defaultValue: true },
  { name: "php_mode", label: "PHP mode", type: "select", defaultValue: "shared", options: [
    { label: "Shared FPM pools", value: "shared" },
    { label: "Isolated per-user FPM", value: "isolated" },
  ] },
  { name: "cron_enabled", label: "Cron enabled", type: "checkbox", defaultValue: true },
];

export function PackagesPage() {
  const [packages, packagesActions] = createResource(() => api.get<Package[]>("/v1/packages"));
  const [addOpen, setAddOpen] = createSignal(false);
  const [editing, setEditing] = createSignal<Package | null>(null);
  const [removing, setRemoving] = createSignal<Package | null>(null);

  const columns: Column<Package>[] = [
    { header: "ID", render: (pkg) => <code class="mono">{pkg.id}</code> },
    { header: "Name", render: (pkg) => <strong>{pkg.name}</strong> },
    { header: "PHP", render: (pkg) => pkg.default_php },
    {
      header: "Storage",
      render: (pkg) => `${pkg.quota_mb} MiB · ${pkg.quota_inodes} inodes`,
    },
    {
      header: "Limits",
      render: (pkg) => `CPU ${pkg.cpu_quota_percent}% · mem ${pkg.memory_limit_mb} MiB · IO ${pkg.io_weight} · tasks ${pkg.max_processes}`,
    },
    {
      header: "Counts",
      render: (pkg) => `domains ${pkg.max_domains} · db ${pkg.max_databases} · apps ${pkg.max_apps} · keys ${pkg.max_ssh_keys} · cron ${pkg.max_cron_jobs}`,
    },
    {
      header: "Feature gates",
      render: (pkg) => `${pkg.php_mode} PHP · SFTP ${pkg.sftp_enabled ? "on" : "off"} · WebDAV ${pkg.webdav_enabled ? "on" : "off"} · shell ${pkg.ssh_shell_enabled ? "on" : "off"} · cron ${pkg.cron_enabled ? "on" : "off"}`,
    },
    {
      header: "Bandwidth",
      render: (pkg) => `${pkg.bandwidth_mb} MiB/month · rate ${pkg.bandwidth_rate_kbps} KiB/s`,
    },
    {
      header: "",
      render: (pkg) => (
        <span class="row-actions">
          <Button type="button" size="sm" variant="secondary" onClick={() => setEditing(pkg)}>
            Edit
          </Button>
          <Button type="button" size="sm" variant="danger" onClick={() => setRemoving(pkg)}>
            Remove
          </Button>
        </span>
      ),
    },
  ];

  async function savePackage(values: Record<string, unknown>): Promise<void> {
    const current = editing();
    if (current) {
      await api.patch<Package>(`/v1/packages/${current.id}`, values);
      toast.success(`Package ${values.name ?? current.name} updated`);
    } else {
      await api.post<Package>("/v1/packages", values);
      toast.success(`Package ${values.name} created`);
    }
    setAddOpen(false);
    setEditing(null);
    await packagesActions.refetch();
  }

  async function removePackage(): Promise<void> {
    const target = removing();
    if (!target) return;
    await api.delete(`/v1/packages/${target.id}`);
    toast.success(`Package ${target.name} removed`);
    setRemoving(null);
    await packagesActions.refetch();
  }

  if (!isRoot()) {
    return (
      <div class="stack">
        <ErrorBanner message="Only root administrators can manage packages." />
      </div>
    );
  }

  return (
    <div class="stack">
      <PageHeader
        title="Packages"
        subtitle="Flat limit sets assigned to users, with optional per-user overrides."
        actions={
          <Button type="button" variant="primary" icon={<PlusIcon class="btn-icon" />} onClick={() => setAddOpen(true)}>
            Add package
          </Button>
        }
      />
      <Card>
        <Show when={packages.error}>
          <ErrorBanner message={apiErrorMessage(packages.error)} />
        </Show>
        <Show when={packages()} fallback={<div class="loading">Loading packages…</div>}>
          <DataTable columns={columns} rows={packages() ?? []} empty="No packages defined." />
        </Show>
      </Card>

      <FormModal
        open={addOpen() || editing() !== null}
        title={editing() ? `Edit package ${editing()!.name}` : "Add package"}
        description="Zero means unlimited for count, quota and bandwidth limits. Resource limits apply through the standard systemd user slice where supported."
        fields={packageFields}
        initial={editing() ? { ...editing() } : { default_php: "8.2" }}
        submitLabel={editing() ? "Save changes" : "Create package"}
        submitIcon={editing() ? undefined : <PlusIcon class="btn-icon" />}
        onSubmit={savePackage}
        onClose={() => {
          setAddOpen(false);
          setEditing(null);
        }}
      />
      <ConfirmDialog
        open={removing() !== null}
        title="Remove package"
        message={`Remove package ${removing()?.name ?? ""}? Assigned packages cannot be removed until every user is moved or cleared.`}
        confirmLabel="Remove package"
        danger
        onConfirm={removePackage}
        onClose={() => setRemoving(null)}
      />
    </div>
  );
}
