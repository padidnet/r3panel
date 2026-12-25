import { Show, createResource, createSignal } from "solid-js";
import { Button } from "../ui/Button";
import { Badge, Card, ErrorBanner, KeyValue, KeyValueGrid } from "../ui/Feedback";
import { FormModal, type FieldSpec } from "../ui/FormModal";
import { toast } from "../ui/Toast";
import { api, apiErrorMessage } from "../../lib/api";
import { formatBytes } from "../../lib/format";
import type { BandwidthUsage, Package, User, UserLimits } from "../../lib/types";

const overrideFields: FieldSpec[] = [
  { name: "quota_mb", label: "Quota override (MiB)", type: "number", min: 0, nullable: true },
  { name: "quota_inodes", label: "Inode override", type: "number", min: 0, nullable: true },
  { name: "bandwidth_mb", label: "Monthly bandwidth override (MiB)", type: "number", min: 0, nullable: true },
  { name: "cpu_quota_percent", label: "CPU quota override (%)", type: "number", min: 0, max: 10000, nullable: true },
  { name: "memory_limit_mb", label: "Memory limit override (MiB)", type: "number", min: 0, nullable: true },
  { name: "io_weight", label: "IO weight override", type: "number", min: 0, max: 10000, nullable: true },
  { name: "max_processes", label: "Max processes override", type: "number", min: 0, nullable: true },
  { name: "bandwidth_rate_kbps", label: "HTTP rate cap override (KiB/s)", type: "number", min: 0, max: 1000000, nullable: true },
  { name: "max_domains", label: "Max domains override", type: "number", min: 0, nullable: true },
  { name: "max_databases", label: "Max databases override", type: "number", min: 0, nullable: true },
  { name: "max_ssh_keys", label: "Max SSH keys override", type: "number", min: 0, nullable: true },
  { name: "max_cron_jobs", label: "Max cron jobs override", type: "number", min: 0, nullable: true },
  { name: "php", label: "PHP override", nullable: true, placeholder: "8.3", hint: "Leave blank to clear the override." },
  { name: "clear", label: "Clear all overrides first", type: "checkbox", hint: "When checked, all other fields are ignored." },
];

export function UserLimitsPanel(props: {
  user: User;
  admin?: boolean;
  onChanged: () => Promise<void> | void;
}) {
  const admin = () => props.admin === true;
  const [limits, limitsActions] = createResource(() => props.user.id, (id) =>
    api.get<UserLimits>(`/v1/users/${id}/limits`),
  );
  const [bandwidth, bandwidthActions] = createResource(() => props.user.id, (id) =>
    api.get<BandwidthUsage>(`/v1/users/${id}/bandwidth`),
  );
  const [packages] = createResource(
    () => (admin() ? "packages" : null),
    () => api.get<Package[]>("/v1/packages"),
  );
  const [showPackage, setShowPackage] = createSignal(false);
  const [showOverrides, setShowOverrides] = createSignal(false);

  async function refreshLocal(): Promise<void> {
    await props.onChanged();
    await Promise.all([limitsActions.refetch(), bandwidthActions.refetch()]);
  }

  async function assignPackage(values: Record<string, unknown>): Promise<void> {
    const raw = values.package_id;
    const packageId = raw === null || raw === undefined || raw === "" ? null : Number(raw);
    await api.post(`/v1/users/${props.user.id}/package`, { package_id: packageId });
    toast.success(packageId === null ? "Package cleared" : "Package assigned");
    await refreshLocal();
  }

  async function saveOverrides(values: Record<string, unknown>): Promise<void> {
    const payload: Record<string, unknown> = values.clear ? { clear: true } : { ...values };
    delete payload.clear;
    await api.patch<UserLimits>(`/v1/users/${props.user.id}/limits`, payload);
    toast.success(values.clear ? "All overrides cleared" : "Overrides updated");
    await refreshLocal();
  }

  const packageFields = (): FieldSpec[] => [
    {
      name: "package_id",
      label: "Package",
      type: "select",
      nullable: true,
      options: (packages() ?? []).map((pkg) => ({
        label: `${pkg.name} (#${pkg.id})`,
        value: String(pkg.id),
      })),
    },
  ];

  return (
    <div class="stack">
      <Show when={limits.error}>
        <ErrorBanner message={apiErrorMessage(limits.error)} />
      </Show>
      <Show when={bandwidth.error}>
        <ErrorBanner message={apiErrorMessage(bandwidth.error)} />
      </Show>
      <div class="grid-2">
        <Card
          title="Package and overrides"
          subtitle="Effective values resolve override, then package, then current user values."
          actions={
            <Show when={admin()}>
              <div class="row-actions">
                <Button type="button" size="sm" variant="secondary" onClick={() => setShowPackage(true)}>
                  Assign package
                </Button>
                <Button type="button" size="sm" variant="secondary" onClick={() => setShowOverrides(true)}>
                  Edit overrides
                </Button>
              </div>
            </Show>
          }
        >
          <Show when={limits()} fallback={<div class="loading">Loading limits…</div>}>
            {(view) => (
              <KeyValueGrid>
                <KeyValue label="Package">
                  {view().package_id === null ? "none" : `${view().package ?? "package"} (#${view().package_id})`}
                </KeyValue>
                <KeyValue label="Overrides">
                  {describeOverrides(view().overrides)}
                </KeyValue>
                <KeyValue label="Quota">{view().effective.quota_mb} MiB · {view().effective.quota_inodes} inodes</KeyValue>
                <KeyValue label="PHP">{view().effective.php}</KeyValue>
                <KeyValue label="Monthly bandwidth">{view().effective.bandwidth_mb} MiB</KeyValue>
                <KeyValue label="HTTP rate cap">{view().effective.bandwidth_rate_kbps} KiB/s per connection</KeyValue>
                <KeyValue label="CPU quota">{view().effective.cpu_quota_percent}%</KeyValue>
                <KeyValue label="Memory limit">{view().effective.memory_limit_mb} MiB</KeyValue>
                <KeyValue label="IO weight">{view().effective.io_weight}</KeyValue>
                <KeyValue label="Max processes">{view().effective.max_processes}</KeyValue>
                <KeyValue label="Max domains">{view().effective.max_domains}</KeyValue>
                <KeyValue label="Max databases">{view().effective.max_databases}</KeyValue>
                <KeyValue label="Max SSH keys">{view().effective.max_ssh_keys}</KeyValue>
                <KeyValue label="Max cron jobs">{view().effective.max_cron_jobs}</KeyValue>
              </KeyValueGrid>
            )}
          </Show>
        </Card>

        <Card
          title="Bandwidth"
          subtitle="Monthly nginx-attributed traffic and optional HTTP gate."
          actions={
            <Button type="button" size="sm" variant="secondary" onClick={() => void bandwidthActions.refetch()}>
              Refresh
            </Button>
          }
        >
          <Show when={bandwidth()} fallback={<div class="loading">Loading bandwidth…</div>}>
            {(usage) => (
              <div class="bandwidth-block">
                <p class="metric-line">
                  <strong>{formatBytes(usage().used_bytes)}</strong>{" "}
                  {usage().unlimited ? "used (unlimited)" : `of ${usage().limit_mb} MiB`} in {usage().period}
                </p>
                <Show when={!usage().unlimited}>
                  <progress class="progress" max="100" value={Math.min(100, Math.max(0, usage().percent ?? 0))} />
                  <p class="hint">Usage: {usage().percent ?? 0}%</p>
                </Show>
                <div class="inline-badges">
                  <Show when={usage().limited}><Badge tone="danger">HTTP limited</Badge></Show>
                  <Show when={usage().warned}><Badge tone="warn">warning recorded</Badge></Show>
                  <Show when={usage().unlimited}><Badge tone="neutral">unlimited</Badge></Show>
                </div>
                <p class="hint">Bandwidth is monthly nginx-attributed transfer; SFTP, SSH and database traffic are not counted.</p>
              </div>
            )}
          </Show>
        </Card>
      </div>

      <Show when={admin()}>
        <FormModal
          open={showPackage()}
          title="Assign package"
          fields={packageFields()}
          initial={{ package_id: props.user.package_id === null ? "" : String(props.user.package_id) }}
          onSubmit={assignPackage}
          onClose={() => setShowPackage(false)}
        />
        <FormModal
          open={showOverrides()}
          title="Edit per-user overrides"
          description="Blank fields clear that override. Zero is a real value and means unlimited for quota/count/bandwidth limits. Check “Clear all overrides first” to reset every override."
          fields={overrideFields}
          initial={{ ...(limits()?.overrides ?? {}), clear: false }}
          onSubmit={saveOverrides}
          onClose={() => setShowOverrides(false)}
        />
      </Show>
    </div>
  );
}

function describeOverrides(overrides: UserLimits["overrides"]): string {
  const entries = Object.entries(overrides).filter(([, value]) => value !== null && value !== undefined);
  if (entries.length === 0) return "none";
  return entries.map(([key, value]) => `${key}=${String(value)}`).join(" · ");
}

