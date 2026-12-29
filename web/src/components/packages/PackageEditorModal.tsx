import { For, Show, createEffect, createSignal, on } from "solid-js";
import { Button } from "../ui/Button";
import { Badge, ErrorBanner, FormSection } from "../ui/Feedback";
import { Field, SegmentedControl, Select, TextInput, ToggleRow } from "../ui/Inputs";
import { Modal } from "../ui/Modal";
import { DatabaseIcon, FilesIcon, MonitorIcon, PackageIcon, SlidersIcon } from "../ui/Icons";
import { apiErrorMessage } from "../../lib/api";
import type { Package, PhpVersion } from "../../lib/types";

interface Draft {
  name: string;
  default_php: string;
  quota_mb: string;
  quota_inodes: string;
  bandwidth_mb: string;
  bandwidth_rate_kbps: string;
  cpu_quota_percent: string;
  memory_limit_mb: string;
  io_weight: string;
  max_processes: string;
  max_domains: string;
  max_databases: string;
  max_ssh_keys: string;
  max_cron_jobs: string;
  max_apps: string;
  sftp_enabled: boolean;
  webdav_enabled: boolean;
  ssh_shell_enabled: boolean;
  php_enabled: boolean;
  php_mode: "shared" | "isolated";
  cron_enabled: boolean;
}

interface NumericSpec {
  key:
    | "quota_mb"
    | "quota_inodes"
    | "bandwidth_mb"
    | "bandwidth_rate_kbps"
    | "cpu_quota_percent"
    | "memory_limit_mb"
    | "io_weight"
    | "max_processes"
    | "max_domains"
    | "max_databases"
    | "max_ssh_keys"
    | "max_cron_jobs"
    | "max_apps";
  label: string;
  hint?: string;
  min: number;
  max?: number;
}

const quotaFields: NumericSpec[] = [
  { key: "quota_mb", label: "Disk quota (MiB)", hint: "0 = unlimited", min: 0 },
  { key: "quota_inodes", label: "Inode quota", hint: "0 = unlimited", min: 0 },
  { key: "bandwidth_mb", label: "Monthly bandwidth (MiB)", hint: "0 = unlimited", min: 0 },
  { key: "bandwidth_rate_kbps", label: "HTTP rate cap (KiB/s)", hint: "Per connection; 0 = off", min: 0, max: 1_000_000 },
];

const computeFields: NumericSpec[] = [
  { key: "cpu_quota_percent", label: "CPU quota (%)", hint: "100 = one full core; 0 = unlimited", min: 0, max: 10_000 },
  { key: "memory_limit_mb", label: "Memory limit (MiB)", hint: "0 = unlimited", min: 0 },
  { key: "io_weight", label: "IO weight", hint: "1–10000; 0 = host default", min: 0, max: 10_000 },
  { key: "max_processes", label: "Max processes", hint: "0 = unlimited", min: 0 },
];

const countFields: NumericSpec[] = [
  { key: "max_domains", label: "Max domains", hint: "0 disables domains", min: 0 },
  { key: "max_databases", label: "Max databases", hint: "0 blocks creation", min: 0 },
  { key: "max_ssh_keys", label: "Max SSH keys", hint: "0 = unlimited", min: 0 },
  { key: "max_cron_jobs", label: "Max cron jobs", hint: "0 = unlimited", min: 0 },
];

function emptyDraft(): Draft {
  return {
    name: "",
    default_php: "8.2",
    quota_mb: "0",
    quota_inodes: "0",
    bandwidth_mb: "0",
    bandwidth_rate_kbps: "0",
    cpu_quota_percent: "0",
    memory_limit_mb: "0",
    io_weight: "0",
    max_processes: "0",
    max_domains: "1",
    max_databases: "1",
    max_ssh_keys: "0",
    max_cron_jobs: "0",
    max_apps: "0",
    sftp_enabled: true,
    webdav_enabled: true,
    ssh_shell_enabled: false,
    php_enabled: true,
    php_mode: "shared",
    cron_enabled: true,
  };
}

function draftFromPackage(pkg: Package | null): Draft {
  if (!pkg) return emptyDraft();
  return {
    name: pkg.name,
    default_php: pkg.default_php,
    quota_mb: String(pkg.quota_mb),
    quota_inodes: String(pkg.quota_inodes),
    bandwidth_mb: String(pkg.bandwidth_mb),
    bandwidth_rate_kbps: String(pkg.bandwidth_rate_kbps),
    cpu_quota_percent: String(pkg.cpu_quota_percent),
    memory_limit_mb: String(pkg.memory_limit_mb),
    io_weight: String(pkg.io_weight),
    max_processes: String(pkg.max_processes),
    max_domains: String(pkg.max_domains),
    max_databases: String(pkg.max_databases),
    max_ssh_keys: String(pkg.max_ssh_keys),
    max_cron_jobs: String(pkg.max_cron_jobs),
    max_apps: String(pkg.max_apps),
    sftp_enabled: pkg.sftp_enabled,
    webdav_enabled: pkg.webdav_enabled,
    ssh_shell_enabled: pkg.ssh_shell_enabled,
    php_enabled: pkg.php_enabled,
    php_mode: pkg.php_mode === "isolated" ? "isolated" : "shared",
    cron_enabled: pkg.cron_enabled,
  };
}

function limitLabel(value: number, unit: string): string {
  return value === 0 ? `Unlimited ${unit}` : `${value} ${unit}`;
}

export function PackageEditorModal(props: {
  open: boolean;
  pkg: Package | null;
  phpVersions: PhpVersion[];
  onSubmit: (payload: Record<string, unknown>) => Promise<void>;
  onClose: () => void;
}) {
  const [draft, setDraft] = createSignal<Draft>(emptyDraft());
  const [errors, setErrors] = createSignal<Record<string, string>>({});
  const [error, setError] = createSignal("");
  const [busy, setBusy] = createSignal(false);

  createEffect(
    on(
      () => props.open,
      (open) => {
        if (!open) return;
        setDraft(draftFromPackage(props.pkg));
        setErrors({});
        setError("");
        setBusy(false);
      },
    ),
  );

  const phpOptions = () => {
    const defaults = props.phpVersions.map((info) => info.version);
    const current = draft().default_php;
    if (current && !defaults.includes(current)) defaults.unshift(current);
    if (defaults.length === 0) defaults.push("8.2");
    return defaults;
  };

  const update = <K extends keyof Draft>(key: K, value: Draft[K]): void => {
    setDraft((current) => ({ ...current, [key]: value }));
    if (errors()[key]) {
      setErrors((current) => {
        const next = { ...current };
        delete next[key];
        return next;
      });
    }
  };

  const appsEnabled = () => Number(draft().max_apps) > 0;

  function validate(): Record<string, unknown> | null {
    const next: Record<string, string> = {};
    const current = draft();
    const name = current.name.trim();
    if (!name) next.name = "Package name is required";
    else if (!/^[a-z][a-z0-9_-]{1,31}$/.test(name)) {
      next.name = "Use 2–32 lowercase letters, digits, hyphen or underscore";
    } else if (name === "none" || name === "default") {
      next.name = "That package name is reserved";
    }
    if (!current.default_php.trim()) next.default_php = "Choose a PHP version";
    const payload: Record<string, unknown> = {
      name,
      default_php: current.default_php,
      sftp_enabled: current.sftp_enabled,
      webdav_enabled: current.webdav_enabled,
      ssh_shell_enabled: current.ssh_shell_enabled,
      php_enabled: current.php_enabled,
      php_mode: current.php_mode,
      cron_enabled: current.cron_enabled,
    };
    for (const field of [...quotaFields, ...computeFields, ...countFields]) {
      const raw = current[field.key].trim();
      const value = Number(raw);
      if (!raw || !Number.isInteger(value)) {
        next[field.key] = "Enter a whole number";
      } else if (value < field.min) {
        next[field.key] = `Minimum is ${field.min}`;
      } else if (field.max !== undefined && value > field.max) {
        next[field.key] = `Maximum is ${field.max}`;
      } else {
        payload[field.key] = value;
      }
    }
    const appsRaw = current.max_apps.trim();
    const appsValue = Number(appsRaw);
    if (!appsRaw || !Number.isInteger(appsValue) || appsValue < 0) {
      next.max_apps = "Enter 0 or a positive whole number";
    } else {
      payload.max_apps = appsValue;
    }
    setErrors(next);
    return Object.keys(next).length > 0 ? null : payload;
  }

  async function submit(event: SubmitEvent): Promise<void> {
    event.preventDefault();
    const payload = validate();
    if (!payload) return;
    setBusy(true);
    setError("");
    try {
      await props.onSubmit(payload);
      props.onClose();
    } catch (failure) {
      setError(apiErrorMessage(failure));
    } finally {
      setBusy(false);
    }
  }

  const renderNumeric = (field: NumericSpec) => (
    <Field
      label={field.label}
      hint={field.hint}
      error={errors()[field.key]}
      required
    >
      <TextInput
        type="number"
        min={field.min}
        max={field.max}
        value={draft()[field.key]}
        invalid={Boolean(errors()[field.key])}
        onInput={(event) => update(field.key, event.currentTarget.value)}
      />
    </Field>
  );

  return (
    <Modal
      open={props.open}
      title={props.pkg ? `Edit package · ${props.pkg.name}` : "Create hosting package"}
      size="xl"
      kicker="Package policy"
      onClose={() => {
        if (!busy()) props.onClose();
      }}
    >
      <form class="package-editor" onSubmit={(event) => void submit(event)}>
        <p class="editor-lead">
          Shape the exact feature matrix and resource ceiling for every account assigned to this
          package. Changes reconcile through the root helper.
        </p>

        <div class="editor-layout">
          <div class="editor-main">
            <FormSection
              title="Identity"
              description="A short package slug and the PHP version used for new accounts by default."
              icon={<PackageIcon />}
            >
              <div class="form-grid">
                <Field label="Package name" hint="Lowercase slug; 2–32 characters." error={errors().name} required>
                  <TextInput
                    value={draft().name}
                    placeholder="starter"
                    invalid={Boolean(errors().name)}
                    onInput={(event) => update("name", event.currentTarget.value)}
                  />
                </Field>
                <Field label="Default PHP" hint="Used by Adminer and newly created users." error={errors().default_php} required>
                  <Select
                    value={draft().default_php}
                    invalid={Boolean(errors().default_php)}
                    onChange={(event) => update("default_php", event.currentTarget.value)}
                  >
                    <For each={phpOptions()}>{(version) => <option value={version}>{version}</option>}</For>
                  </Select>
                </Field>
              </div>
            </FormSection>

            <FormSection
              title="Service switches"
              description="Toggle individual hosting services on or off. The switch sits on the right of each row."
              icon={<SlidersIcon />}
            >
              <div class="switch-stack">
                <ToggleRow
                  label="PHP hosting"
                  description="PHP-FPM pools and per-domain FastCGI execution, including Adminer."
                  checked={draft().php_enabled}
                  onChange={(checked) => update("php_enabled", checked)}
                />
                <Show when={draft().php_enabled}>
                  <div class="toggle-detail">
                    <div class="toggle-detail-copy">
                      <strong>PHP execution mode</strong>
                      <span>Shared pools are dense-host friendly; isolated mode starts one FPM master per user.</span>
                    </div>
                    <SegmentedControl
                      value={draft().php_mode}
                      ariaLabel="PHP execution mode"
                      options={[
                        { label: "Shared", value: "shared", hint: "Per-version shared FPM master" },
                        { label: "Isolated", value: "isolated", hint: "Private FPM master per user" },
                      ]}
                      onChange={(value) => update("php_mode", value)}
                    />
                  </div>
                </Show>

                <ToggleRow
                  label="SFTP access"
                  description="Chrooted SFTP with managed keys and optional password login."
                  checked={draft().sftp_enabled}
                  onChange={(checked) => {
                    update("sftp_enabled", checked);
                    if (!checked) update("ssh_shell_enabled", false);
                  }}
                />
                <ToggleRow
                  label="SSH shell"
                  description={draft().sftp_enabled ? "Interactive shell inside the user slice. Requires SFTP." : "Enable SFTP first."}
                  checked={draft().ssh_shell_enabled}
                  disabled={!draft().sftp_enabled}
                  onChange={(checked) => update("ssh_shell_enabled", checked)}
                />
                <ToggleRow
                  label="WebDAV & Files"
                  description="Dufs file manager, HTTP file API and WebDAV endpoint."
                  checked={draft().webdav_enabled}
                  onChange={(checked) => update("webdav_enabled", checked)}
                />
                <ToggleRow
                  label="Cron jobs"
                  description="Scheduled jobs dispatched by root cron into transient systemd units."
                  checked={draft().cron_enabled}
                  onChange={(checked) => update("cron_enabled", checked)}
                />
                <ToggleRow
                  label="App hosting"
                  description="Long-running Python, Node.js, Lua, binary or custom processes. These run arbitrary tenant code on the shared host kernel (not containers/VMs); enable only for trusted accounts unless externally sandboxed."
                  checked={appsEnabled()}
                  onChange={(checked) =>
                    update("max_apps", checked ? "1" : "0")
                  }
                />
                <Show when={appsEnabled()}>
                  <div class="toggle-detail">
                    <div class="toggle-detail-copy">
                      <strong>Maximum apps per user</strong>
                      <span>Additional apps beyond this count are rejected by the shared control layer.</span>
                    </div>
                    <div class="toggle-detail-number">
                      <TextInput
                        type="number"
                        min={1}
                        value={draft().max_apps}
                        aria-label="Maximum apps per user"
                        invalid={Boolean(errors().max_apps)}
                        onInput={(event) => update("max_apps", event.currentTarget.value)}
                      />
                    </div>
                  </div>
                </Show>
              </div>
            </FormSection>

            <FormSection
              title="Quotas & bandwidth"
              description="Storage ceilings, monthly traffic allowance and optional per-connection shaping."
              icon={<FilesIcon />}
            >
              <div class="form-grid">{quotaFields.map(renderNumeric)}</div>
            </FormSection>

            <FormSection
              title="Compute limits"
              description="Applied through the standard systemd user slice where supported."
              icon={<MonitorIcon />}
            >
              <div class="form-grid">{computeFields.map(renderNumeric)}</div>
            </FormSection>

            <FormSection
              title="Resource counts"
              description="Zero disables domains and database creation; zero on keys/cron means unlimited."
              icon={<DatabaseIcon />}
            >
              <div class="form-grid">{countFields.map(renderNumeric)}</div>
            </FormSection>
          </div>

          <aside class="editor-aside">
            <div class="editor-summary">
              <div class="editor-summary-head">
                <span class="editor-summary-icon"><PackageIcon /></span>
                <div>
                  <strong>{draft().name.trim() || "Untitled package"}</strong>
                  <span>Package summary</span>
                </div>
                <Badge tone={draft().php_enabled ? "info" : "neutral"}>
                  {draft().php_enabled
                    ? draft().php_mode === "isolated"
                      ? "Isolated"
                      : "Shared"
                    : "PHP off"}
                </Badge>
              </div>
              <div class="summary-feature-list">
                <SummaryFeature label="PHP" on={draft().php_enabled} value={draft().php_enabled ? `${draft().php_mode} · ${draft().default_php}` : "Disabled"} />
                <SummaryFeature label="SFTP" on={draft().sftp_enabled} />
                <SummaryFeature label="SSH shell" on={draft().sftp_enabled && draft().ssh_shell_enabled} />
                <SummaryFeature label="WebDAV" on={draft().webdav_enabled} />
                <SummaryFeature label="Cron" on={draft().cron_enabled} />
                <SummaryFeature label="Apps" on={appsEnabled()} value={appsEnabled() ? `up to ${draft().max_apps || "0"}` : "Disabled"} />
              </div>
              <dl class="summary-metrics">
                <div>
                  <dt>Storage</dt>
                  <dd>{limitLabel(Number(draft().quota_mb) || 0, "MiB")}</dd>
                </div>
                <div>
                  <dt>Bandwidth</dt>
                  <dd>{limitLabel(Number(draft().bandwidth_mb) || 0, "MiB / mo")}</dd>
                </div>
                <div>
                  <dt>Domains</dt>
                  <dd>{draft().max_domains === "0" ? "Disabled" : draft().max_domains || "1"}</dd>
                </div>
                <div>
                  <dt>Databases</dt>
                  <dd>{draft().max_databases === "0" ? "Disabled" : draft().max_databases || "1"}</dd>
                </div>
              </dl>
            </div>
            <div class="editor-aside-note">
              <strong>How limits resolve</strong>
              <p>Per-user overrides win over package values. Effective limits drive both the shared control layer and root helper.</p>
            </div>
          </aside>
        </div>

        <Show when={error()}>
          <ErrorBanner message={error()} />
        </Show>

        <footer class="modal-actions editor-actions">
          <Button type="button" variant="ghost" onClick={props.onClose} disabled={busy()}>
            Cancel
          </Button>
          <Button type="submit" variant="primary" loading={busy()} icon={props.pkg ? undefined : <PackageIcon class="btn-icon" />}>
            {props.pkg ? "Save package" : "Create package"}
          </Button>
        </footer>
      </form>
    </Modal>
  );
}

function SummaryFeature(props: { label: string; on: boolean; value?: string }) {
  return (
    <div class={`summary-feature${props.on ? " is-on" : ""}`}>
      <span class="summary-feature-dot" aria-hidden="true" />
      <span class="summary-feature-label">{props.label}</span>
      <span class="summary-feature-value">{props.value ?? (props.on ? "Enabled" : "Disabled")}</span>
    </div>
  );
}
