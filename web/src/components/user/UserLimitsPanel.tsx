import { For, Show, createResource, createSignal } from "solid-js";
import { Button } from "../ui/Button";
import { Badge, Card, ErrorBanner } from "../ui/Feedback";
import { FormModal, type FieldSpec } from "../ui/FormModal";
import { toast } from "../ui/Toast";
import { PackageIcon } from "../ui/Icons";
import { UserOverridesModal } from "./UserOverridesModal";
import { api, apiErrorMessage } from "../../lib/api";
import { formatBytes } from "../../lib/format";
import type { BandwidthUsage, Package, PhpVersion, User, UserLimits } from "../../lib/types";

const overrideLabels: Record<string, string> = {
  quota_mb: "Disk quota",
  quota_inodes: "Inode quota",
  bandwidth_mb: "Monthly bandwidth",
  bandwidth_rate_kbps: "HTTP rate cap",
  cpu_quota_percent: "CPU quota",
  memory_limit_mb: "Memory limit",
  io_weight: "IO weight",
  max_processes: "Max processes",
  max_domains: "Max domains",
  max_databases: "Max databases",
  max_ssh_keys: "Max SSH keys",
  max_cron_jobs: "Max cron jobs",
  max_apps: "Max apps",
  sftp_enabled: "SFTP",
  webdav_enabled: "WebDAV & Files",
  ssh_shell_enabled: "SSH shell",
  php_enabled: "PHP hosting",
  php_mode: "PHP mode",
  cron_enabled: "Cron",
  php: "PHP version",
};

const overrideOrder = [
  "sftp_enabled",
  "ssh_shell_enabled",
  "webdav_enabled",
  "php_enabled",
  "php_mode",
  "php",
  "cron_enabled",
  "quota_mb",
  "quota_inodes",
  "bandwidth_mb",
  "bandwidth_rate_kbps",
  "cpu_quota_percent",
  "memory_limit_mb",
  "io_weight",
  "max_processes",
  "max_domains",
  "max_databases",
  "max_ssh_keys",
  "max_cron_jobs",
  "max_apps",
];

function formatOverrideValue(key: string, value: unknown): string {
  if (typeof value === "boolean") return value ? "On" : "Off";
  if (key.endsWith("_mb")) return `${value} MiB`;
  if (key === "quota_inodes") return `${value} inodes`;
  if (key === "bandwidth_rate_kbps") return `${value} KiB/s`;
  if (key === "cpu_quota_percent") return `${value}%`;
  if (key === "php") return `PHP ${value}`;
  return String(value);
}

function overrideEntries(overrides: UserLimits["overrides"]): [string, unknown][] {
  const record = overrides as unknown as Record<string, unknown>;
  const seen = new Set<string>();
  const entries: [string, unknown][] = [];
  for (const key of overrideOrder) {
    const value = record[key];
    if (value !== null && value !== undefined) {
      entries.push([key, value]);
      seen.add(key);
    }
  }
  for (const [key, value] of Object.entries(record)) {
    if (!seen.has(key) && value !== null && value !== undefined) {
      entries.push([key, value]);
    }
  }
  return entries;
}

function featureGates(effective: UserLimits["effective"]) {
  return [
    {
      key: "php",
      label: "PHP",
      on: effective.php_enabled,
      value: effective.php_enabled
        ? `${effective.php} · ${effective.php_mode}`
        : "Disabled",
    },
    {
      key: "sftp",
      label: "SFTP",
      on: effective.sftp_enabled,
      value: effective.sftp_enabled ? "Enabled" : "Disabled",
    },
    {
      key: "webdav",
      label: "WebDAV & Files",
      on: effective.webdav_enabled,
      value: effective.webdav_enabled ? "Enabled" : "Disabled",
    },
    {
      key: "ssh",
      label: "SSH shell",
      on: effective.ssh_shell_enabled,
      value: effective.ssh_shell_enabled ? "Enabled" : "Disabled",
    },
    {
      key: "cron",
      label: "Cron",
      on: effective.cron_enabled,
      value: effective.cron_enabled ? "Enabled" : "Disabled",
    },
    {
      key: "apps",
      label: "Apps",
      on: effective.max_apps > 0,
      value: effective.max_apps > 0 ? `Up to ${effective.max_apps}` : "Disabled",
    },
  ];
}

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
  const [phpVersions] = createResource(
    () => (admin() ? "php-versions" : null),
    () => api.get<PhpVersion[]>("/v1/php/versions"),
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

  async function saveOverrides(payload: Record<string, unknown>): Promise<void> {
    await api.patch<UserLimits>(`/v1/users/${props.user.id}/limits`, payload);
    toast.success(payload.clear ? "All overrides cleared" : "Overrides updated");
    await refreshLocal();
  }

  const packageFields = (): FieldSpec[] => [
    {
      name: "package_id",
      label: "Hosting package",
      type: "select",
      nullable: true,
      hint: "Clearing the package keeps current user-level limits as the effective values.",
      options: (packages() ?? []).map((pkg) => ({
        label: `${pkg.name} (#${pkg.id})`,
        value: String(pkg.id),
      })),
    },
  ];

  const effective = () => limits()?.effective;

  return (
    <div class="stack limits-panel">
      <Show when={limits.error}>
        <ErrorBanner message={apiErrorMessage(limits.error)} />
      </Show>
      <Show when={bandwidth.error}>
        <ErrorBanner message={apiErrorMessage(bandwidth.error)} />
      </Show>

      <div class="limits-layout">
        <Card
          class="limits-main-card"
          title="Package & overrides"
          subtitle="Effective values resolve per-user overrides first, then the assigned package, then current account values."
          actions={
            <Show when={admin()}>
              <div class="row-actions">
                <Button
                  type="button"
                  size="sm"
                  variant="secondary"
                  onClick={() => setShowPackage(true)}
                >
                  Assign package
                </Button>
                <Button
                  type="button"
                  size="sm"
                  variant="primary"
                  disabled={limits() === undefined}
                  onClick={() => setShowOverrides(true)}
                >
                  Edit overrides
                </Button>
              </div>
            </Show>
          }
        >
          <Show when={limits()} fallback={<div class="loading">Loading limits…</div>}>
            {(view) => {
              const overridden = () => overrideEntries(view().overrides);
              return (
                <div class="limits-content">
                  <div class="package-assignment">
                    <span class="package-assignment-icon">
                      <PackageIcon />
                    </span>
                    <div class="package-assignment-copy">
                      <span class="package-assignment-label">Assigned package</span>
                      <Show
                        when={view().package_id !== null}
                        fallback={<strong>No package assigned</strong>}
                      >
                        <strong>
                          {view().package}
                          <span class="package-assignment-id">#{view().package_id}</span>
                        </strong>
                      </Show>
                    </div>
                    <Badge tone={overridden().length > 0 ? "warn" : "neutral"}>
                      {overridden().length > 0
                        ? `${overridden().length} override${overridden().length === 1 ? "" : "s"}`
                        : "No overrides"}
                    </Badge>
                  </div>

                  <section class="limits-section">
                    <div class="limits-section-head">
                      <h3>Active features</h3>
                      <span class="hint">Effective service switches for this account</span>
                    </div>
                    <div class="limits-gates">
                      <For each={featureGates(view().effective)}>
                        {(gate) => (
                          <div class={`limits-gate${gate.on ? " is-on" : " is-off"}`}>
                            <span class="limits-gate-dot" aria-hidden="true" />
                            <div>
                              <span class="limits-gate-label">{gate.label}</span>
                              <strong class="limits-gate-value">{gate.value}</strong>
                            </div>
                          </div>
                        )}
                      </For>
                    </div>
                  </section>

                  <section class="limits-section">
                    <div class="limits-section-head">
                      <h3>Effective limits</h3>
                      <span class="hint">Applied through user slice and shared control layer</span>
                    </div>
                    <div class="limits-metrics">
                      <div class="limits-metric">
                        <span>Disk quota</span>
                        <strong>
                          {view().effective.quota_mb === 0
                            ? "Unlimited"
                            : `${view().effective.quota_mb} MiB`}
                        </strong>
                        <small>
                          {view().effective.quota_inodes === 0
                            ? "Unlimited inodes"
                            : `${view().effective.quota_inodes} inodes`}
                        </small>
                      </div>
                      <div class="limits-metric">
                        <span>Monthly bandwidth</span>
                        <strong>
                          {view().effective.bandwidth_mb === 0
                            ? "Unlimited"
                            : `${view().effective.bandwidth_mb} MiB`}
                        </strong>
                        <small>
                          {view().effective.bandwidth_rate_kbps === 0
                            ? "No HTTP rate cap"
                            : `${view().effective.bandwidth_rate_kbps} KiB/s cap`}
                        </small>
                      </div>
                      <div class="limits-metric">
                        <span>CPU quota</span>
                        <strong>
                          {view().effective.cpu_quota_percent === 0
                            ? "Unlimited"
                            : `${view().effective.cpu_quota_percent}%`}
                        </strong>
                        <small>
                          {view().effective.cpu_quota_percent === 0
                            ? "No CPU ceiling"
                            : `${(view().effective.cpu_quota_percent / 100).toFixed(2)} cores`}
                        </small>
                      </div>
                      <div class="limits-metric">
                        <span>Memory limit</span>
                        <strong>
                          {view().effective.memory_limit_mb === 0
                            ? "Unlimited"
                            : `${view().effective.memory_limit_mb} MiB`}
                        </strong>
                        <small>
                          {view().effective.max_processes === 0
                            ? "Unlimited processes"
                            : `${view().effective.max_processes} processes max`}
                        </small>
                      </div>
                    </div>

                    <dl class="limits-detail-grid">
                      <div class="limits-detail">
                        <dt>PHP runtime</dt>
                        <dd>
                          <code class="mono">{view().effective.php}</code> ·{" "}
                          {view().effective.php_mode}
                        </dd>
                      </div>
                      <div class="limits-detail">
                        <dt>HTTP rate cap</dt>
                        <dd>
                          {view().effective.bandwidth_rate_kbps === 0
                            ? "No cap"
                            : `${view().effective.bandwidth_rate_kbps} KiB/s`}
                        </dd>
                      </div>
                      <div class="limits-detail">
                        <dt>IO weight</dt>
                        <dd>
                          {view().effective.io_weight === 0
                            ? "Host default"
                            : view().effective.io_weight}
                        </dd>
                      </div>
                      <div class="limits-detail">
                        <dt>Max processes</dt>
                        <dd>
                          {view().effective.max_processes === 0
                            ? "Unlimited"
                            : view().effective.max_processes}
                        </dd>
                      </div>
                      <div class="limits-detail">
                        <dt>Max domains</dt>
                        <dd>
                          {view().effective.max_domains === 0
                            ? "Disabled"
                            : view().effective.max_domains}
                        </dd>
                      </div>
                      <div class="limits-detail">
                        <dt>Max databases</dt>
                        <dd>
                          {view().effective.max_databases === 0
                            ? "Disabled"
                            : view().effective.max_databases}
                        </dd>
                      </div>
                      <div class="limits-detail">
                        <dt>Max SSH keys</dt>
                        <dd>
                          {view().effective.max_ssh_keys === 0
                            ? "Unlimited"
                            : view().effective.max_ssh_keys}
                        </dd>
                      </div>
                      <div class="limits-detail">
                        <dt>Max cron jobs</dt>
                        <dd>
                          {view().effective.max_cron_jobs === 0
                            ? "Unlimited"
                            : view().effective.max_cron_jobs}
                        </dd>
                      </div>
                      <div class="limits-detail">
                        <dt>Max apps</dt>
                        <dd>
                          {view().effective.max_apps === 0
                            ? "Disabled"
                            : view().effective.max_apps}
                        </dd>
                      </div>
                    </dl>
                  </section>

                  <section class="limits-section">
                    <div class="limits-section-head">
                      <h3>Per-user overrides</h3>
                      <Show when={admin()}>
                        <button
                          type="button"
                          class="link-action"
                          disabled={limits() === undefined}
                          onClick={() => setShowOverrides(true)}
                        >
                          {overridden().length > 0 ? "Edit overrides" : "Add override"}
                        </button>
                      </Show>
                    </div>
                    <Show
                      when={overridden().length > 0}
                      fallback={
                        <p class="hint">
                          Every value is inherited from{" "}
                          {view().package === null ? "account defaults" : `package ${view().package}`}.
                        </p>
                      }
                    >
                      <div class="override-chip-list">
                        <For each={overridden()}>
                          {([key, value]) => (
                            <span class="override-chip">
                              <span class="override-chip-label">
                                {overrideLabels[key] ?? key}
                              </span>
                              <strong>{formatOverrideValue(key, value)}</strong>
                            </span>
                          )}
                        </For>
                      </div>
                    </Show>
                  </section>
                </div>
              );
            }}
          </Show>
        </Card>

        <Card
          class="bandwidth-card"
          title="Bandwidth"
          subtitle="Monthly nginx-attributed traffic and optional HTTP gate."
          actions={
            <Button
              type="button"
              size="sm"
              variant="secondary"
              onClick={() => void bandwidthActions.refetch()}
            >
              Refresh
            </Button>
          }
        >
          <Show when={bandwidth()} fallback={<div class="loading">Loading bandwidth…</div>}>
            {(usage) => {
              const percent = () => Math.min(100, Math.max(0, usage().percent ?? 0));
              const tone = () => {
                if (usage().limited) return "is-danger";
                if (percent() >= 80) return "is-warn";
                return "";
              };
              return (
                <div class="bandwidth-block">
                  <div class="bandwidth-headline">
                    <span class="bandwidth-eyebrow">Used in {usage().period}</span>
                    <strong class="bandwidth-used">{formatBytes(usage().used_bytes)}</strong>
                    <span class="bandwidth-limit">
                      {usage().unlimited
                        ? "Unlimited monthly transfer"
                        : `of ${usage().limit_mb} MiB monthly allowance`}
                    </span>
                  </div>

                  <Show
                    when={!usage().unlimited}
                    fallback={
                      <div class="progress progress-unlimited" aria-hidden="true">
                        <span style={{ width: "100%" }} />
                      </div>
                    }
                  >
                    <div
                      class="progress"
                      role="progressbar"
                      aria-valuemin="0"
                      aria-valuemax="100"
                      aria-valuenow={percent()}
                    >
                      <span class={tone()} style={{ width: `${percent()}%` }} />
                    </div>
                    <div class="bandwidth-scale">
                      <span>{usage().percent ?? 0}% used</span>
                      <span>{Math.max(0, 100 - (usage().percent ?? 0))}% remaining</span>
                    </div>
                  </Show>

                  <div class="inline-badges">
                    <Show when={usage().limited}>
                      <Badge tone="danger">HTTP limited</Badge>
                    </Show>
                    <Show when={usage().warned}>
                      <Badge tone="warn">Warning recorded</Badge>
                    </Show>
                    <Show when={usage().unlimited}>
                      <Badge tone="neutral">Unlimited</Badge>
                    </Show>
                  </div>

                  <div class="bandwidth-facts">
                    <div>
                      <span>Monthly limit</span>
                      <strong>{usage().unlimited ? "None" : `${usage().limit_mb} MiB`}</strong>
                    </div>
                    <div>
                      <span>HTTP rate cap</span>
                      <strong>
                        {effective()?.bandwidth_rate_kbps
                          ? `${effective()?.bandwidth_rate_kbps} KiB/s`
                          : "No cap"}
                      </strong>
                    </div>
                  </div>

                  <p class="hint bandwidth-note">
                    Bandwidth is monthly nginx-attributed transfer; SFTP, SSH and database traffic are
                    not counted.
                  </p>
                </div>
              );
            }}
          </Show>
        </Card>
      </div>

      <Show when={admin()}>
        <FormModal
          open={showPackage()}
          title="Assign package"
          description="Choose the package that supplies this account's baseline limits and feature switches."
          fields={packageFields()}
          initial={{
            package_id: (() => {
              const assigned = limits() !== undefined ? limits()?.package_id : props.user.package_id;
              return assigned === null || assigned === undefined ? "" : String(assigned);
            })(),
          }}
          onSubmit={assignPackage}
          onClose={() => setShowPackage(false)}
        />
        <UserOverridesModal
          open={showOverrides()}
          user={props.user}
          limits={limits()}
          phpVersions={phpVersions() ?? []}
          onSubmit={saveOverrides}
          onClose={() => setShowOverrides(false)}
        />
      </Show>
    </div>
  );
}
