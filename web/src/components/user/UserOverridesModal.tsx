import { For, Show, createEffect, createSignal, on } from "solid-js";
import { Button } from "../ui/Button";
import { Badge, ErrorBanner, FormSection } from "../ui/Feedback";
import { Field, SegmentedControl, Select, TextInput, ToggleRow } from "../ui/Inputs";
import { Modal } from "../ui/Modal";
import { apiErrorMessage } from "../../lib/api";
import {
  DatabaseIcon,
  FilesIcon,
  GlobeIcon,
  KeyIcon,
  MonitorIcon,
  PackageIcon,
  SlidersIcon,
} from "../ui/Icons";
import type { PhpVersion, User, UserLimits } from "../../lib/types";

type GateKey = "sftp_enabled" | "webdav_enabled" | "ssh_shell_enabled" | "php_enabled" | "cron_enabled";
type NumericKey =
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

interface NumericSpec {
  key: NumericKey;
  label: string;
  hint?: string;
  min: number;
  max?: number;
}

interface Draft {
  gates: Record<GateKey, boolean | null>;
  php_mode: "shared" | "isolated" | null;
  php: string;
  numbers: Record<NumericKey, string>;
}

const gates: { key: GateKey; label: string; description: string }[] = [
  {
    key: "php_enabled",
    label: "PHP hosting",
    description: "PHP-FPM runtime, per-domain FastCGI and Adminer.",
  },
  {
    key: "sftp_enabled",
    label: "SFTP access",
    description: "Chrooted SFTP login with managed keys.",
  },
  {
    key: "webdav_enabled",
    label: "WebDAV & Files",
    description: "Dufs file manager and WebDAV file endpoint.",
  },
  {
    key: "ssh_shell_enabled",
    label: "SSH shell",
    description: "Interactive shell inside the user slice; requires SFTP.",
  },
  {
    key: "cron_enabled",
    label: "Cron jobs",
    description: "Scheduled jobs dispatched into transient systemd units.",
  },
];

const quotaFields: NumericSpec[] = [
  { key: "quota_mb", label: "Disk quota (MiB)", min: 0 },
  { key: "quota_inodes", label: "Inode quota", min: 0 },
  { key: "bandwidth_mb", label: "Monthly bandwidth (MiB)", min: 0 },
  { key: "bandwidth_rate_kbps", label: "HTTP rate cap (KiB/s)", min: 0, max: 1_000_000 },
];

const computeFields: NumericSpec[] = [
  { key: "cpu_quota_percent", label: "CPU quota (%)", min: 0, max: 10_000 },
  { key: "memory_limit_mb", label: "Memory limit (MiB)", min: 0 },
  { key: "io_weight", label: "IO weight", min: 0, max: 10_000 },
  { key: "max_processes", label: "Max processes", min: 0 },
];

const countFields: NumericSpec[] = [
  { key: "max_domains", label: "Max domains", min: 0 },
  { key: "max_databases", label: "Max databases", min: 0 },
  { key: "max_ssh_keys", label: "Max SSH keys", min: 0 },
  { key: "max_cron_jobs", label: "Max cron jobs", min: 0 },
  { key: "max_apps", label: "Max apps", min: 0 },
];

const allNumeric = [...quotaFields, ...computeFields, ...countFields];

function emptyDraft(): Draft {
  return {
    gates: {
      sftp_enabled: null,
      webdav_enabled: null,
      ssh_shell_enabled: null,
      php_enabled: null,
      cron_enabled: null,
    },
    php_mode: null,
    php: "",
    numbers: {
      quota_mb: "",
      quota_inodes: "",
      bandwidth_mb: "",
      bandwidth_rate_kbps: "",
      cpu_quota_percent: "",
      memory_limit_mb: "",
      io_weight: "",
      max_processes: "",
      max_domains: "",
      max_databases: "",
      max_ssh_keys: "",
      max_cron_jobs: "",
      max_apps: "",
    },
  };
}

function draftFromLimits(limits: UserLimits | undefined): Draft {
  const draft = emptyDraft();
  if (!limits) return draft;
  const overrides = limits.overrides;
  draft.gates = {
    sftp_enabled: overrides.sftp_enabled ?? null,
    webdav_enabled: overrides.webdav_enabled ?? null,
    ssh_shell_enabled: overrides.ssh_shell_enabled ?? null,
    php_enabled: overrides.php_enabled ?? null,
    cron_enabled: overrides.cron_enabled ?? null,
  };
  draft.php_mode = overrides.php_mode ?? null;
  draft.php = overrides.php ?? "";
  for (const field of allNumeric) {
    const value = overrides[field.key];
    draft.numbers[field.key] = value === null || value === undefined ? "" : String(value);
  }
  return draft;
}

export function UserOverridesModal(props: {
  open: boolean;
  user: User;
  limits: UserLimits | undefined;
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
        setDraft(draftFromLimits(props.limits));
        setErrors({});
        setError("");
        setBusy(false);
      },
    ),
  );

  const effective = () => props.limits?.effective;

  const phpOptions = () => {
    const values = props.phpVersions.map((info) => info.version);
    const inherited = effective()?.php ?? props.user.php;
    if (inherited && !values.includes(inherited)) values.unshift(inherited);
    return values;
  };

  const resolvedNumber = (key: NumericKey): number => {
    const raw = draft().numbers[key].trim();
    if (raw === "") return Number(effective()?.[key] ?? 0);
    const parsed = Number(raw);
    return Number.isFinite(parsed) ? parsed : 0;
  };

  function setGate(key: GateKey, value: boolean | null): void {
    setDraft((current) => {
      const nextGates = { ...current.gates, [key]: value };
      if (key === "sftp_enabled" && value === false) {
        const inheritedShell = effective()?.ssh_shell_enabled ?? false;
        if (nextGates.ssh_shell_enabled === true || (nextGates.ssh_shell_enabled === null && inheritedShell)) {
          nextGates.ssh_shell_enabled = false;
        }
      }
      return { ...current, gates: nextGates };
    });
  }

  function setNumber(key: NumericKey, value: string): void {
    setDraft((current) => ({ ...current, numbers: { ...current.numbers, [key]: value } }));
    if (errors()[key]) {
      setErrors((current) => {
        const next = { ...current };
        delete next[key];
        return next;
      });
    }
  }

  function buildPayload(): Record<string, unknown> | null {
    const nextErrors: Record<string, string> = {};
    const payload: Record<string, unknown> = {};
    for (const gate of gates) {
      payload[gate.key] = draft().gates[gate.key];
    }
    payload.php_mode = draft().php_mode;
    payload.php = draft().php.trim() === "" ? null : draft().php.trim();
    for (const field of allNumeric) {
      const raw = draft().numbers[field.key].trim();
      if (raw === "") {
        payload[field.key] = null;
        continue;
      }
      const value = Number(raw);
      if (!Number.isInteger(value)) {
        nextErrors[field.key] = "Enter a whole number or leave blank to inherit";
      } else if (value < field.min) {
        nextErrors[field.key] = `Minimum is ${field.min}`;
      } else if (field.max !== undefined && value > field.max) {
        nextErrors[field.key] = `Maximum is ${field.max}`;
      } else {
        payload[field.key] = value;
      }
    }
    setErrors(nextErrors);
    return Object.keys(nextErrors).length > 0 ? null : payload;
  }

  async function submitPayload(payload: Record<string, unknown>): Promise<void> {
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

  async function submit(event: SubmitEvent): Promise<void> {
    event.preventDefault();
    const payload = buildPayload();
    if (!payload) return;
    await submitPayload(payload);
  }

  const renderNumber = (field: NumericSpec) => (
    <Field
      label={field.label}
      hint={`Inherited: ${effective()?.[field.key] ?? "—"}`}
      error={errors()[field.key]}
    >
      <TextInput
        type="number"
        min={field.min}
        max={field.max}
        value={draft().numbers[field.key]}
        placeholder={`Inherited · ${effective()?.[field.key] ?? ""}`}
        invalid={Boolean(errors()[field.key])}
        onInput={(event) => setNumber(field.key, event.currentTarget.value)}
      />
    </Field>
  );

  const isOverridden = (key: GateKey) => draft().gates[key] !== null;
  const effectiveGate = (key: GateKey): boolean => {
    const override = draft().gates[key];
    return override === null ? Boolean(effective()?.[key]) : override;
  };
  const phpEnabled = () => effectiveGate("php_enabled");
  const sftpEnabled = () => effectiveGate("sftp_enabled");

  return (
    <Modal
      open={props.open}
      title={`Override limits · ${props.user.username}`}
      size="xl"
      kicker="Per-user policy"
      onClose={() => {
        if (!busy()) props.onClose();
      }}
    >
      <form class="package-editor override-editor" onSubmit={(event) => void submit(event)}>
        <p class="editor-lead">
          Overrides replace the assigned package for this account only. Leave a value blank or use
          Inherit to return to the package policy.
        </p>

        <div class="editor-layout">
          <div class="editor-main">
            <FormSection
              title="Service switches"
              description="Each switch reflects the effective value and simplifies toggling an inherited gate."
              icon={<SlidersIcon />}
            >
              <div class="switch-stack">
                <For each={gates}>
                  {(gate) => (
                    <ToggleRow
                      label={gate.label}
                      description={gate.description}
                      checked={effectiveGate(gate.key)}
                      disabled={gate.key === "ssh_shell_enabled" && !sftpEnabled()}
                      meta={
                        <Show
                          when={isOverridden(gate.key)}
                          fallback={<Badge tone="neutral">Inherited</Badge>}
                        >
                          <Badge tone="info">Override</Badge>
                        </Show>
                      }
                      onReset={isOverridden(gate.key) ? () => setGate(gate.key, null) : undefined}
                      resetLabel={`Use ${props.limits?.package ?? "base"}`}
                      onChange={(checked) => setGate(gate.key, checked)}
                    />
                  )}
                </For>
              </div>
            </FormSection>

            <FormSection
              title="PHP runtime"
              description="Optionally override the effective PHP version and execution mode."
              icon={<GlobeIcon />}
            >
              <Show when={phpEnabled()} fallback={<p class="field-hint">PHP hosting is disabled for this account.</p>}>
                <div class="override-runtime-grid">
                  <div class="override-mode-card">
                    <div class="toggle-detail-copy">
                      <strong>PHP execution mode</strong>
                      <span>
                        {draft().php_mode === null
                          ? `Inherited: ${effective()?.php_mode ?? "shared"}`
                          : "Explicit override for this account."}
                      </span>
                    </div>
                    <div class="override-mode-controls">
                      <SegmentedControl
                        value={draft().php_mode ?? effective()?.php_mode ?? "shared"}
                        ariaLabel="PHP mode override"
                        options={[
                          { label: "Shared", value: "shared" },
                          { label: "Isolated", value: "isolated" },
                        ]}
                        onChange={(value) => setDraft((current) => ({ ...current, php_mode: value }))}
                      />
                      <Show when={draft().php_mode !== null}>
                        <button
                          type="button"
                          class="toggle-reset"
                          onClick={() => setDraft((current) => ({ ...current, php_mode: null }))}
                        >
                          Use package
                        </button>
                      </Show>
                    </div>
                  </div>
                  <Field label="PHP version override" hint="Blank inherits the package version.">
                    <Select
                      value={draft().php}
                      onChange={(event) => setDraft((current) => ({ ...current, php: event.currentTarget.value }))}
                    >
                      <option value="">Inherit · {effective()?.php ?? props.user.php}</option>
                      <For each={phpOptions()}>{(version) => <option value={version}>{version}</option>}</For>
                    </Select>
                  </Field>
                </div>
              </Show>
            </FormSection>

            <FormSection
              title="Quotas & bandwidth"
              description="Blank fields inherit the package; zero is a real unlimited value where supported."
              icon={<FilesIcon />}
            >
              <div class="form-grid">{quotaFields.map(renderNumber)}</div>
            </FormSection>

            <FormSection
              title="Compute limits"
              description="Per-user systemd slice caps overriding package defaults."
              icon={<MonitorIcon />}
            >
              <div class="form-grid">{computeFields.map(renderNumber)}</div>
            </FormSection>

            <FormSection
              title="Resource counts"
              description="Zero disables domains, databases and apps; zero on other counts means unlimited."
              icon={<DatabaseIcon />}
            >
              <div class="form-grid">{countFields.map(renderNumber)}</div>
            </FormSection>
          </div>

          <aside class="editor-aside">
            <div class="editor-summary">
              <div class="editor-summary-head">
                <span class="editor-summary-icon"><PackageIcon /></span>
                <div>
                  <strong>{props.user.username}</strong>
                  <span>{props.limits?.package ? `Package · ${props.limits.package}` : "No package assigned"}</span>
                </div>
              </div>
              <div class="summary-feature-list">
                <OverrideSummaryFeature
                  label="PHP"
                  on={phpEnabled()}
                  value={
                    phpEnabled()
                      ? `${draft().php || effective()?.php || props.user.php} · ${
                          draft().php_mode ?? effective()?.php_mode ?? "shared"
                        }`
                      : "Disabled"
                  }
                />
                <OverrideSummaryFeature label="SFTP" on={sftpEnabled()} />
                <OverrideSummaryFeature label="SSH shell" on={sftpEnabled() && effectiveGate("ssh_shell_enabled")} />
                <OverrideSummaryFeature label="WebDAV" on={effectiveGate("webdav_enabled")} />
                <OverrideSummaryFeature label="Cron" on={effectiveGate("cron_enabled")} />
                <OverrideSummaryFeature
                  label="Apps"
                  on={resolvedNumber("max_apps") > 0}
                  value={
                    resolvedNumber("max_apps") > 0
                      ? `Up to ${resolvedNumber("max_apps")}`
                      : "Disabled"
                  }
                />
              </div>
              <dl class="summary-metrics">
                <div>
                  <dt>Quota</dt>
                  <dd>{resolvedNumber("quota_mb") === 0 ? "Unlimited" : `${resolvedNumber("quota_mb")} MiB`}</dd>
                </div>
                <div>
                  <dt>Bandwidth</dt>
                  <dd>{resolvedNumber("bandwidth_mb") === 0 ? "Unlimited" : `${resolvedNumber("bandwidth_mb")} MiB`}</dd>
                </div>
                <div>
                  <dt>Domains</dt>
                  <dd>{resolvedNumber("max_domains") === 0 ? "Disabled" : resolvedNumber("max_domains")}</dd>
                </div>
                <div>
                  <dt>Databases</dt>
                  <dd>{resolvedNumber("max_databases") === 0 ? "Disabled" : resolvedNumber("max_databases")}</dd>
                </div>
              </dl>
              <div class="override-count">
                <KeyIcon />
                <span>Blank fields inherit from {props.limits?.package ?? "base values"}.</span>
              </div>
            </div>
            <button
              type="button"
              class="btn btn-danger-soft override-reset-all"
              disabled={busy()}
              onClick={() => void submitPayload({ clear: true })}
            >
              Reset all overrides
            </button>
          </aside>
        </div>

        <Show when={error()}>
          <ErrorBanner message={error()} />
        </Show>

        <footer class="modal-actions editor-actions">
          <Button type="button" variant="ghost" onClick={props.onClose} disabled={busy()}>
            Cancel
          </Button>
          <Button type="submit" variant="primary" loading={busy()}>
            Save overrides
          </Button>
        </footer>
      </form>
    </Modal>
  );
}

function OverrideSummaryFeature(props: { label: string; on: boolean; value?: string }) {
  return (
    <div class={`summary-feature${props.on ? " is-on" : ""}`}>
      <span class="summary-feature-dot" aria-hidden="true" />
      <span class="summary-feature-label">{props.label}</span>
      <span class="summary-feature-value">{props.value ?? (props.on ? "Enabled" : "Disabled")}</span>
    </div>
  );
}
