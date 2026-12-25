import { Show, createResource, createSignal } from "solid-js";
import { Button } from "../ui/Button";
import { ConfirmDialog } from "../ui/ConfirmDialog";
import { CopyField } from "../ui/CopyField";
import { Badge, Card, ErrorBanner } from "../ui/Feedback";
import { DataTable, type Column } from "../ui/DataTable";
import { FormModal, type FieldSpec } from "../ui/FormModal";
import { PlusIcon } from "../ui/Icons";
import { toast } from "../ui/Toast";
import { api, apiErrorMessage } from "../../lib/api";
import { domainStatusTone, formatDate } from "../../lib/format";
import type { Domain, User, VerifyResponse } from "../../lib/types";

const addFields: FieldSpec[] = [
  { name: "host", label: "Hostname", required: true, placeholder: "shop.example.com" },
  { name: "web_path", label: "Web path", placeholder: "public_html", defaultValue: "public_html", hint: "Relative to the user's home." },
  { name: "php", label: "PHP version", placeholder: "8.2", hint: "Defaults to the user's default PHP." },
];

const editFields: FieldSpec[] = [
  { name: "web_path", label: "Web path", placeholder: "public_html" },
  { name: "php", label: "PHP version", placeholder: "8.2" },
];

export function UserDomainsPanel(props: { user: User }) {
  const [domains, domainsActions] = createResource(() => props.user.id, (id) =>
    api.get<Domain[]>(`/v1/users/${id}/domains`),
  );
  const [addOpen, setAddOpen] = createSignal(false);
  const [editing, setEditing] = createSignal<Domain | null>(null);
  const [removing, setRemoving] = createSignal<Domain | null>(null);

  async function createDomain(values: Record<string, unknown>): Promise<void> {
    await api.post<Domain>(`/v1/users/${props.user.id}/domains`, values);
    toast.success("Domain binding created; verify its TXT record next");
    setAddOpen(false);
    await domainsActions.refetch();
  }

  async function updateDomain(values: Record<string, unknown>): Promise<void> {
    const target = editing();
    if (!target) return;
    await api.patch<Domain>(
      `/v1/users/${props.user.id}/domains/${encodeURIComponent(target.host)}`,
      values,
    );
    toast.success(`Domain ${target.host} updated`);
    setEditing(null);
    await domainsActions.refetch();
  }

  async function verifyDomain(domain: Domain): Promise<void> {
    try {
      await api.post<VerifyResponse>(
        `/v1/users/${props.user.id}/domains/${encodeURIComponent(domain.host)}/verify`,
      );
      toast.success(`Verification queued for ${domain.host}`);
      await domainsActions.refetch();
    } catch (failure) {
      toast.error(apiErrorMessage(failure));
    }
  }

  async function removeDomain(): Promise<void> {
    const target = removing();
    if (!target) return;
    await api.delete(`/v1/users/${props.user.id}/domains/${encodeURIComponent(target.host)}`);
    toast.success(`Domain ${target.host} removed`);
    setRemoving(null);
    await domainsActions.refetch();
  }

  const columns: Column<Domain>[] = [
    { header: "Host", render: (domain) => <strong>{domain.host}</strong> },
    { header: "Web path", render: (domain) => <code class="mono">{domain.web_path}</code> },
    { header: "PHP", render: (domain) => domain.php },
    { header: "Status", render: (domain) => <Badge tone={domainStatusTone(domain.status)}>{domain.status}</Badge> },
    {
      header: "DNS verification",
      render: (domain) => (
        <div class="copy-stack">
          <CopyField label="TXT name" value={domain.txt_name} />
          <CopyField label="TXT value" value={domain.txt_value} />
        </div>
      ),
    },
    { header: "Verified", render: (domain) => formatDate(domain.verified_at) },
    {
      header: "",
      render: (domain) => (
        <span class="row-actions">
          <Button type="button" size="sm" variant="secondary" onClick={() => void verifyDomain(domain)}>
            Verify
          </Button>
          <Button type="button" size="sm" variant="secondary" onClick={() => setEditing(domain)}>
            Edit
          </Button>
          <Button type="button" size="sm" variant="danger" onClick={() => setRemoving(domain)}>
            Remove
          </Button>
        </span>
      ),
    },
  ];

  return (
    <div class="stack">
      <Card
        title="Manage domains"
        subtitle="Hostnames bind to the user's relative web path after DNS TXT ownership verification."
        actions={
          <Button type="button" variant="primary" size="sm" icon={<PlusIcon class="btn-icon" />} onClick={() => setAddOpen(true)}>
            Add domain
          </Button>
        }
      >
        <Show when={domains.error}>
          <ErrorBanner message={apiErrorMessage(domains.error)} />
        </Show>
        <Show when={domains()} fallback={<div class="loading">Loading domains…</div>}>
          <DataTable columns={columns} rows={domains() ?? []} empty="No domains bound yet." />
        </Show>
        <p class="hint">
          Point the domain's A/CNAME at this host only after verification. TLS certificates are operator- or user-managed.
        </p>
      </Card>

      <FormModal
        open={addOpen()}
        title="Add domain"
        description="Create the printed TXT record, then verify the domain before pointing DNS traffic here."
        fields={addFields}
        initial={{ web_path: "public_html" }}
        submitLabel="Add domain"
        submitIcon={<PlusIcon class="btn-icon" />}
        onSubmit={createDomain}
        onClose={() => setAddOpen(false)}
      />
      <FormModal
        open={editing() !== null}
        title={`Edit ${editing()?.host ?? "domain"}`}
        fields={editFields}
        initial={editing() ? { web_path: editing()!.web_path, php: editing()!.php } : {}}
        onSubmit={updateDomain}
        onClose={() => setEditing(null)}
      />
      <ConfirmDialog
        open={removing() !== null}
        title="Remove domain"
        message={`Remove the binding for ${removing()?.host ?? ""}? DNS records remain under your control.`}
        confirmLabel="Remove domain"
        danger
        onConfirm={removeDomain}
        onClose={() => setRemoving(null)}
      />
    </div>
  );
}
