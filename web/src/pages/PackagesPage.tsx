import { For, Show, createMemo, createResource, createSignal } from "solid-js";
import { Button } from "../components/ui/Button";
import { ConfirmDialog } from "../components/ui/ConfirmDialog";
import { Badge, Card, EmptyState, ErrorBanner, PageHeader } from "../components/ui/Feedback";
import { ToggleRow } from "../components/ui/Inputs";
import { toast } from "../components/ui/Toast";
import { PackageIcon, PlusIcon } from "../components/ui/Icons";
import { PackageEditorModal } from "../components/packages/PackageEditorModal";
import { api, apiErrorMessage } from "../lib/api";
import { isRoot } from "../lib/session";
import type { Package, PhpReloadOutcome, PhpRuntime, PhpVersion } from "../lib/types";

type FeatureKey =
  | "php_enabled"
  | "sftp_enabled"
  | "webdav_enabled"
  | "ssh_shell_enabled"
  | "cron_enabled"
  | "apps";

function packageFeatures(pkg: Package): {
  key: FeatureKey;
  label: string;
  description: string;
  checked: boolean;
  disabled?: boolean;
}[] {
  return [
    {
      key: "php_enabled",
      label: "PHP",
      description: pkg.php_enabled
        ? `${pkg.php_mode === "isolated" ? "Isolated" : "Shared"} FPM pools · default ${pkg.default_php}`
        : "PHP-FPM hosting and Adminer are disabled.",
      checked: pkg.php_enabled,
    },
    {
      key: "sftp_enabled",
      label: "SFTP",
      description: "Chrooted file transfer with managed keys and password sync.",
      checked: pkg.sftp_enabled,
    },
    {
      key: "webdav_enabled",
      label: "WebDAV & Files",
      description: "Dufs file manager, HTTP file browser and WebDAV.",
      checked: pkg.webdav_enabled,
    },
    {
      key: "ssh_shell_enabled",
      label: "SSH shell",
      description: pkg.sftp_enabled
        ? "Interactive shell in the user slice."
        : "Requires SFTP to be enabled.",
      checked: pkg.ssh_shell_enabled,
      disabled: !pkg.sftp_enabled,
    },
    {
      key: "cron_enabled",
      label: "Cron",
      description: "Scheduled jobs dispatched into transient systemd units.",
      checked: pkg.cron_enabled,
    },
    {
      key: "apps",
      label: "Apps",
      description:
        pkg.max_apps > 0
          ? `Up to ${pkg.max_apps} long-running process${pkg.max_apps === 1 ? "" : "es"} per account (shared-kernel tenant code; trusted accounts only unless externally sandboxed).`
          : "Long-running app hosting is disabled.",
      checked: pkg.max_apps > 0,
    },
  ];
}

function limitText(value: number, unit: string): string {
  return value === 0 ? "Unlimited" : `${value} ${unit}`;
}

export function PackagesPage() {
  const [packages, packagesActions] = createResource(() => api.get<Package[]>("/v1/packages"));
  const [phpVersions] = createResource(() => api.get<PhpVersion[]>("/v1/php/versions"));
  const [phpRuntime, phpRuntimeActions] = createResource(() =>
    isRoot() ? api.get<PhpRuntime>("/v1/php/runtime") : Promise.resolve(null),
  );
  const [reloadingPhp, setReloadingPhp] = createSignal(false);
  const [editorOpen, setEditorOpen] = createSignal(false);
  const [editing, setEditing] = createSignal<Package | null>(null);
  const [removing, setRemoving] = createSignal<Package | null>(null);
  const [pendingKey, setPendingKey] = createSignal<string | null>(null);

  const overview = createMemo(() => {
    const rows = packages() ?? [];
    return {
      count: rows.length,
      php: rows.filter((pkg) => pkg.php_enabled).length,
      isolated: rows.filter((pkg) => pkg.php_enabled && pkg.php_mode === "isolated").length,
      apps: rows.filter((pkg) => pkg.max_apps > 0).length,
      webdav: rows.filter((pkg) => pkg.webdav_enabled).length,
    };
  });

  function openCreate(): void {
    setEditing(null);
    setEditorOpen(true);
  }

  function openEdit(pkg: Package): void {
    setEditing(pkg);
    setEditorOpen(true);
  }

  async function savePackage(payload: Record<string, unknown>): Promise<void> {
    const current = editing();
    if (current) {
      await api.patch<Package>(`/v1/packages/${current.id}`, payload);
      toast.success(`Package ${payload.name ?? current.name} updated`);
    } else {
      await api.post<Package>("/v1/packages", payload);
      toast.success(`Package ${payload.name} created`);
    }
    await packagesActions.refetch();
  }

  async function toggleFeature(pkg: Package, key: FeatureKey, next: boolean): Promise<void> {
    const token = `${pkg.id}:${key}`;
    if (pendingKey()) return;
    setPendingKey(token);
    try {
      let patch: Record<string, unknown>;
      if (key === "apps") {
        patch = { max_apps: next ? Math.max(1, pkg.max_apps) : 0 };
      } else if (key === "sftp_enabled") {
        patch = next
          ? { sftp_enabled: true }
          : { sftp_enabled: false, ssh_shell_enabled: false };
      } else {
        patch = { [key]: next };
      }
      await api.patch<Package>(`/v1/packages/${pkg.id}`, patch);
      const label = key === "apps" ? "Apps" : key === "webdav_enabled" ? "WebDAV & Files" : key === "php_enabled" ? "PHP" : key === "sftp_enabled" ? "SFTP" : key === "ssh_shell_enabled" ? "SSH shell" : "Cron";
      toast.success(`${pkg.name}: ${label} ${next ? "enabled" : "disabled"}`);
      await packagesActions.refetch();
    } catch (failure) {
      toast.error(apiErrorMessage(failure));
    } finally {
      setPendingKey(null);
    }
  }

  async function reloadPhpFpm(): Promise<void> {
    if (reloadingPhp()) return;
    setReloadingPhp(true);
    try {
      const result = await api.post<PhpReloadOutcome>("/v1/php/reload");
      toast.success(result.message);
      await phpRuntimeActions.refetch();
      if (result.status === "pending") {
        window.setTimeout(() => void phpRuntimeActions.refetch(), 1500);
      }
    } catch (failure) {
      toast.error(apiErrorMessage(failure));
    } finally {
      setReloadingPhp(false);
    }
  }

  function eolTone(status: string): "good" | "warn" | "danger" | "neutral" {
    if (status === "active") return "good";
    if (status === "security") return "warn";
    if (status === "eol") return "danger";
    return "neutral";
  }

  function formatBytes(value: number): string {
    if (value <= 0) return "0 B";
    const sizes = ["B", "KiB", "MiB", "GiB"];
    const index = Math.min(sizes.length - 1, Math.floor(Math.log(value) / Math.log(1024)));
    return `${(value / 1024 ** index).toFixed(index === 0 ? 0 : 1)} ${sizes[index]}`;
  }

  async function removePackage(): Promise<void> {
    const target = removing();
    if (!target) return;
    try {
      await api.delete(`/v1/packages/${target.id}`);
      toast.success(`Package ${target.name} removed`);
      setRemoving(null);
      await packagesActions.refetch();
    } catch (failure) {
      toast.error(apiErrorMessage(failure));
    }
  }

  if (!isRoot()) {
    return (
      <div class="stack">
        <ErrorBanner message="Only root administrators can manage packages." />
      </div>
    );
  }

  return (
    <div class="stack packages-page">
      <PageHeader
        title="Hosting packages"
        subtitle="Feature switches, quotas and resource ceilings assigned to hosting accounts. Toggle a service directly on a card or open the full policy editor."
        actions={
          <>
            <Button
              type="button"
              variant="secondary"
              disabled={reloadingPhp()}
              onClick={() => void reloadPhpFpm()}
            >
              {reloadingPhp() ? "Testing PHP-FPM…" : "Test & reload PHP-FPM"}
            </Button>
            <Button type="button" variant="primary" icon={<PlusIcon class="btn-icon" />} onClick={openCreate}>
              Create package
            </Button>
          </>
        }
      />

      <Show when={(packages()?.length ?? 0) > 0}>
        <div class="package-overview">
          <div class="package-overview-item">
            <span class="package-overview-icon"><PackageIcon /></span>
            <div>
              <span class="package-overview-label">Packages</span>
              <strong>{overview().count}</strong>
              <small>policy templates</small>
            </div>
          </div>
          <div class="package-overview-item">
            <span class="package-overview-dot is-blue" aria-hidden="true" />
            <div>
              <span class="package-overview-label">PHP enabled</span>
              <strong>{overview().php}</strong>
              <small>{overview().isolated} isolated · {overview().php - overview().isolated} shared</small>
            </div>
          </div>
          <div class="package-overview-item">
            <span class="package-overview-dot is-teal" aria-hidden="true" />
            <div>
              <span class="package-overview-label">WebDAV / Files</span>
              <strong>{overview().webdav}</strong>
              <small>packages with file access</small>
            </div>
          </div>
          <div class="package-overview-item">
            <span class="package-overview-dot is-amber" aria-hidden="true" />
            <div>
              <span class="package-overview-label">App hosting</span>
              <strong>{overview().apps}</strong>
              <small>packages with app slots</small>
            </div>
          </div>
        </div>
      </Show>

      <Card>
        <div class="card-header">
          <div>
            <h3>PHP-FPM runtime</h3>
            <p class="card-subtitle">
              Live host versions, EOL status, per-user pool limits, active children and bounded slow/error log tails.
            </p>
          </div>
        </div>
        <div class="card-body stack">
          <Show when={phpRuntime.error}>
            <ErrorBanner message={apiErrorMessage(phpRuntime.error)} />
          </Show>
          <Show when={phpRuntime()} fallback={<div class="loading">Loading PHP runtime…</div>}>
            {(runtime) => (
              <>
                <div class="table-container">
                  <div class="table-wrap">
                    <table class="data-table">
                      <thead>
                        <tr>
                          <th scope="col">Version</th>
                          <th scope="col">Service</th>
                          <th scope="col">EOL</th>
                          <th scope="col">Pools</th>
                          <th scope="col">Active children</th>
                          <th scope="col">Memory</th>
                          <th scope="col">Extensions</th>
                        </tr>
                      </thead>
                      <tbody>
                        <For each={runtime().versions}>
                          {(version) => (
                            <tr>
                              <td data-label="Version">
                                <strong>PHP {version.version}</strong>
                                <small>{version.binary_exists ? version.binary : "CLI binary missing"}</small>
                              </td>
                              <td data-label="Service">
                                <Badge tone={version.running ? "good" : "danger"}>
                                  {version.running ? `running` : "down"}
                                </Badge>
                                <small>{version.service}</small>
                              </td>
                              <td data-label="EOL">
                                <Badge tone={eolTone(version.eol_status)}>{version.eol_status}</Badge>
                                <small>security until {version.security_end || "unknown"}</small>
                              </td>
                              <td data-label="Pools">
                                {version.pool_count}
                                <Show when={version.failed_pools > 0}>
                                  <Badge tone="danger">{version.failed_pools} failed</Badge>
                                </Show>
                              </td>
                              <td data-label="Active children">{version.active_children}</td>
                              <td data-label="Memory">{formatBytes(version.memory_bytes)}</td>
                              <td data-label="Extensions">
                                {version.installed_extensions.join(", ") || "none"}
                                <Show when={version.missing_baseline.length > 0}>
                                  <small>missing: {version.missing_baseline.join(", ")}</small>
                                </Show>
                              </td>
                            </tr>
                          )}
                        </For>
                      </tbody>
                    </table>
                  </div>
                </div>
                <Show
                  when={runtime().pools.length > 0}
                  fallback={<EmptyState title="No PHP pools yet">Provisioned PHP users will appear here with their pool limits and live child counts.</EmptyState>}
                >
                  <div class="table-container">
                    <div class="table-wrap">
                      <table class="data-table">
                        <thead>
                          <tr>
                            <th scope="col">User / pool</th>
                            <th scope="col">Mode</th>
                            <th scope="col">Status</th>
                            <th scope="col">Max children</th>
                            <th scope="col">Active</th>
                            <th scope="col">Memory</th>
                            <th scope="col">Logs</th>
                          </tr>
                        </thead>
                        <tbody>
                          <For each={runtime().pools}>
                            {(pool) => (
                              <tr>
                                <td data-label="User / pool">
                                  <strong>{pool.username}</strong>
                                  <small>PHP {pool.php} · {pool.config_exists ? "config present" : "config missing"}</small>
                                </td>
                                <td data-label="Mode">{pool.mode}</td>
                                <td data-label="Status">
                                  <Badge tone={pool.failed ? "danger" : pool.running ? "good" : "neutral"}>
                                    {pool.failed ? "failed" : pool.running ? "running" : "stopped"}
                                  </Badge>
                                </td>
                                <td data-label="Max children">{pool.max_children}</td>
                                <td data-label="Active">{pool.active_children}</td>
                                <td data-label="Memory">{formatBytes(pool.memory_bytes)}</td>
                                <td data-label="Logs">
                                  <details>
                                    <summary>slow / error tails</summary>
                                    <div class="php-log-tail">
                                      <small>{pool.slowlog_path}</small>
                                      <pre class="mono">{pool.slowlog_tail.join("\n") || "No slowlog entries."}</pre>
                                      <small>{pool.error_log_path}</small>
                                      <pre class="mono">{pool.error_log_tail.join("\n") || "No error log entries."}</pre>
                                    </div>
                                  </details>
                                </td>
                              </tr>
                            )}
                          </For>
                        </tbody>
                      </table>
                    </div>
                  </div>
                </Show>
              </>
            )}
          </Show>
        </div>
      </Card>

      <Show when={packages.error}>
        <ErrorBanner message={apiErrorMessage(packages.error)} />
      </Show>

      <Show when={packages()} fallback={<Card><div class="loading">Loading packages…</div></Card>}>
        <Show
          when={(packages()?.length ?? 0) > 0}
          fallback={
            <Card>
              <EmptyState title="No packages yet">
                Create a package to define reusable feature switches, quotas and account limits.
              </EmptyState>
            </Card>
          }
        >
          <div class="package-grid">
            <For each={packages() ?? []}>
              {(pkg) => (
                <article class="package-card">
                  <header class="package-card-head">
                    <div class="package-card-heading">
                      <span class="package-card-mark"><PackageIcon /></span>
                      <div class="package-card-title">
                        <div class="package-card-name-row">
                          <h3>{pkg.name}</h3>
                          <Badge tone={pkg.php_mode === "isolated" ? "info" : "neutral"}>
                            {pkg.php_mode} PHP
                          </Badge>
                        </div>
                        <p>
                          Package #{pkg.id} · default PHP <code class="mono">{pkg.default_php}</code>
                        </p>
                      </div>
                    </div>
                    <div class="package-card-actions">
                      <Button type="button" size="sm" variant="secondary" onClick={() => openEdit(pkg)}>
                        Edit policy
                      </Button>
                      <Button type="button" size="sm" variant="ghost" class="btn-danger-ghost" onClick={() => setRemoving(pkg)}>
                        Remove
                      </Button>
                    </div>
                  </header>

                  <div class="package-card-switches">
                    <For each={packageFeatures(pkg)}>
                      {(feature) => (
                        <ToggleRow
                          class="package-toggle"
                          label={feature.label}
                          description={feature.description}
                          checked={feature.checked}
                          disabled={feature.disabled || (pendingKey() !== null && pendingKey() !== `${pkg.id}:${feature.key}`)}
                          busy={pendingKey() === `${pkg.id}:${feature.key}`}
                          onChange={(checked) => void toggleFeature(pkg, feature.key, checked)}
                        />
                      )}
                    </For>
                  </div>

                  <div class="package-card-metrics">
                    <div class="package-metric">
                      <span>Storage</span>
                      <strong>{limitText(pkg.quota_mb, "MiB")}</strong>
                      <small>{limitText(pkg.quota_inodes, "inodes")}</small>
                    </div>
                    <div class="package-metric">
                      <span>Bandwidth</span>
                      <strong>{limitText(pkg.bandwidth_mb, "MiB / mo")}</strong>
                      <small>Rate {pkg.bandwidth_rate_kbps === 0 ? "unlimited" : `${pkg.bandwidth_rate_kbps} KiB/s`}</small>
                    </div>
                    <div class="package-metric">
                      <span>Compute</span>
                      <strong>{pkg.cpu_quota_percent === 0 ? "Unlimited CPU" : `${pkg.cpu_quota_percent}% CPU`}</strong>
                      <small>{pkg.memory_limit_mb === 0 ? "Unlimited RAM" : `${pkg.memory_limit_mb} MiB RAM`} · {pkg.max_processes === 0 ? "unlimited tasks" : `${pkg.max_processes} tasks`}</small>
                    </div>
                    <div class="package-metric">
                      <span>Counts</span>
                      <strong>{pkg.max_domains === 0 ? "No domains" : `${pkg.max_domains} domain${pkg.max_domains === 1 ? "" : "s"}`}</strong>
                      <small>{pkg.max_databases === 0 ? "no databases" : `${pkg.max_databases} db`} · {pkg.max_apps} apps · {pkg.max_ssh_keys === 0 ? "unlimited keys" : `${pkg.max_ssh_keys} keys`} · {pkg.max_cron_jobs === 0 ? "unlimited cron" : `${pkg.max_cron_jobs} cron`}</small>
                    </div>
                  </div>

                  <footer class="package-card-foot">
                    <span class="package-foot-note">
                      Resource limits apply through the standard user slice; changes reconcile automatically.
                    </span>
                    <code class="package-foot-id">#{pkg.id}</code>
                  </footer>
                </article>
              )}
            </For>
          </div>
        </Show>
      </Show>

      <PackageEditorModal
        open={editorOpen()}
        pkg={editing()}
        phpVersions={phpVersions() ?? []}
        onSubmit={savePackage}
        onClose={() => {
          setEditorOpen(false);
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
