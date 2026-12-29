import { For, Show, createEffect, createResource, createSignal, onCleanup } from "solid-js";
import { Button } from "../ui/Button";
import { ConfirmDialog } from "../ui/ConfirmDialog";
import { CopyField } from "../ui/CopyField";
import { Badge, Card, ErrorBanner } from "../ui/Feedback";
import { DataTable, type Column } from "../ui/DataTable";
import { Field, Select, Textarea, TextInput, ToggleRow } from "../ui/Inputs";
import { Modal } from "../ui/Modal";
import { PlusIcon } from "../ui/Icons";
import { toast } from "../ui/Toast";
import { api, apiErrorMessage } from "../../lib/api";
import { domainStatusTone, formatDate } from "../../lib/format";
import type { App, Domain, DomainPathRoute, PhpVersion, User, UserLimits, VerifyResponse } from "../../lib/types";

type DomainKind = "php" | "static" | "app";
type TlsMode = "off" | "on" | "redirect";
type HostKind = "apex" | "subdomain";
type WizardCertChoice = "acme" | "custom" | "off";
type WizardStep = 1 | 2 | 3;

function readPemFile(
  input: HTMLInputElement,
  setter: (value: string) => void,
  setError: (value: string) => void,
): void {
  const file = input.files?.[0];
  if (!file) return;
  if (file.size > 65536) {
    setError("Certificate/key files are limited to 64 KiB.");
    return;
  }
  const reader = new FileReader();
  reader.onload = () => setter(typeof reader.result === "string" ? reader.result : "");
  reader.onerror = () => setError("Could not read the selected file.");
  reader.readAsText(file);
}

interface IniState {
  memory_limit: string;
  max_execution_time: string;
  upload_max_filesize: string;
  post_max_size: string;
  display_errors: string;
  max_input_vars: string;
  timezone: string;
}

const emptyIni = (): IniState => ({
  memory_limit: "",
  max_execution_time: "",
  upload_max_filesize: "",
  post_max_size: "",
  display_errors: "",
  max_input_vars: "",
  timezone: "",
});

function parseIni(raw: string): IniState {
  const state = emptyIni();
  try {
    const parsed = JSON.parse(raw || "{}") as Record<string, unknown>;
    state.memory_limit = String(parsed.memory_limit ?? "");
    state.max_execution_time = String(parsed.max_execution_time ?? "");
    state.upload_max_filesize = String(parsed.upload_max_filesize ?? "");
    state.post_max_size = String(parsed.post_max_size ?? "");
    state.display_errors = String(parsed.display_errors ?? "");
    state.max_input_vars = String(parsed.max_input_vars ?? "");
    state.timezone = String(parsed["date.timezone"] ?? "");
  } catch {
    // ignore malformed stored JSON
  }
  return state;
}

function serializeIni(state: IniState): string {
  const out: Record<string, string> = {};
  if (state.memory_limit.trim()) out.memory_limit = state.memory_limit.trim();
  if (state.max_execution_time.trim()) out.max_execution_time = state.max_execution_time.trim();
  if (state.upload_max_filesize.trim()) out.upload_max_filesize = state.upload_max_filesize.trim();
  if (state.post_max_size.trim()) out.post_max_size = state.post_max_size.trim();
  if (state.display_errors.trim()) out.display_errors = state.display_errors.trim();
  if (state.max_input_vars.trim()) out.max_input_vars = state.max_input_vars.trim();
  if (state.timezone.trim()) out["date.timezone"] = state.timezone.trim();
  return JSON.stringify(out);
}

function parseExtensions(raw: string): string[] {
  try {
    const parsed = JSON.parse(raw || "[]");
    return Array.isArray(parsed) ? parsed.map(String) : [];
  } catch {
    return [];
  }
}

export function UserDomainsPanel(props: { user: User }) {
  const [domains, domainsActions] = createResource(() => props.user.id, (id) =>
    api.get<Domain[]>(`/v1/users/${id}/domains`),
  );
  const [limits] = createResource(() => props.user.id, (id) =>
    api.get<UserLimits>(`/v1/users/${id}/limits`),
  );
  const [apps] = createResource(() => props.user.id, (id) =>
    api.get<App[]>(`/v1/users/${id}/apps`),
  );
  const [phpVersions] = createResource(() => api.get<PhpVersion[]>("/v1/php/versions"));
  const [removing, setRemoving] = createSignal<Domain | null>(null);
  const [formOpen, setFormOpen] = createSignal(false);
  const [editing, setEditing] = createSignal<Domain | null>(null);
  const [wizardOpen, setWizardOpen] = createSignal(false);
  const [wizardStep, setWizardStep] = createSignal<WizardStep>(1);
  const [wizardDomain, setWizardDomain] = createSignal<Domain | null>(null);
  const [hostKind, setHostKind] = createSignal<HostKind>("subdomain");
  const [wizardCertChoice, setWizardCertChoice] = createSignal<WizardCertChoice>("acme");
  const [wizardRedirect, setWizardRedirect] = createSignal(false);
  const [wizardCertPem, setWizardCertPem] = createSignal("");
  const [wizardKeyPem, setWizardKeyPem] = createSignal("");
  const [wizardBusy, setWizardBusy] = createSignal(false);
  const [wizardError, setWizardError] = createSignal("");
  const [editCertPem, setEditCertPem] = createSignal("");
  const [editKeyPem, setEditKeyPem] = createSignal("");
  const [editCertError, setEditCertError] = createSignal("");

  const [host, setHost] = createSignal("");
  const [kind, setKind] = createSignal<DomainKind>("php");
  const [webPath, setWebPath] = createSignal("public_html");
  const [phpVersion, setPhpVersion] = createSignal("");
  const [ini, setIni] = createSignal<IniState>(emptyIni());
  const [extraOpen, setExtraOpen] = createSignal(false);
  const [extensions, setExtensions] = createSignal<string[]>([]);
  const [spa, setSpa] = createSignal(false);
  const [tlsMode, setTlsMode] = createSignal<TlsMode>("off");
  const [appChoice, setAppChoice] = createSignal("");
  const [manualPort, setManualPort] = createSignal("");
  const [formError, setFormError] = createSignal("");
  const [routes, routesActions] = createResource(
    () => editing()?.host ?? null,
    (host) => (host ? api.get<DomainPathRoute[]>(`/v1/users/${props.user.id}/domains/${encodeURIComponent(host)}/routes`) : Promise.resolve([])),
  );
  const [showRoute, setShowRoute] = createSignal(false);
  const [routePrefix, setRoutePrefix] = createSignal("/api/");
  const [routeKind, setRouteKind] = createSignal<"app" | "static">("app");
  const [routeApp, setRouteApp] = createSignal("");
  const [routePort, setRoutePort] = createSignal("");
  const [routeWebPath, setRouteWebPath] = createSignal("");

  const effective = () => limits()?.effective;
  const phpAllowed = () => effective()?.php_enabled !== false;
  const appsAllowed = () => (effective()?.max_apps ?? 0) > 0;
  const webApps = () => (apps() ?? []).filter((app) => app.port !== null);
  const selectedVersion = () =>
    phpVersion() || phpVersions()?.[0]?.version || props.user.php || "";
  const selectedInfo = () =>
    (phpVersions() ?? []).find((info) => info.version === selectedVersion());
  const isolated = () => effective()?.php_mode === "isolated";

  const wizardLive = (): Domain | null => {
    const current = wizardDomain();
    if (!current) return null;
    return (domains() ?? []).find((domain) => domain.host === current.host) ?? current;
  };

  createEffect(() => {
    if (!wizardOpen() || wizardStep() !== 2) return;
    const current = wizardLive();
    if (current?.status === "verified") return;
    const timer = window.setInterval(() => {
      void domainsActions.refetch();
    }, 2500);
    onCleanup(() => window.clearInterval(timer));
  });

  function openWizard(): void {
    setEditing(null);
    setHost("");
    setHostKind("subdomain");
    setKind(phpAllowed() ? "php" : "static");
    setWebPath("public_html");
    setPhpVersion(phpVersions()?.[0]?.version || props.user.php || "");
    setIni(emptyIni());
    setExtensions([]);
    setExtraOpen(false);
    setSpa(false);
    setTlsMode("off");
    setAppChoice("");
    setManualPort("");
    setFormError("");
    setWizardDomain(null);
    setWizardStep(1);
    setWizardCertChoice("acme");
    setWizardRedirect(false);
    setWizardCertPem("");
    setWizardKeyPem("");
    setWizardError("");
    setWizardBusy(false);
    setShowRoute(false);
    setWizardOpen(true);
  }

  function openAdd(): void {
    openWizard();
  }

  function closeWizard(): void {
    setWizardOpen(false);
    setWizardDomain(null);
    setWizardStep(1);
    setWizardError("");
  }

  async function createWizardDomain(): Promise<void> {
    setWizardError("");
    const rawHost = host().trim().toLowerCase();
    if (!rawHost) {
      setWizardError("Enter the full APEX domain or subdomain, for example example.com or shop.example.com.");
      return;
    }
    const body: Record<string, unknown> = {
      host: rawHost,
      target_kind: kind(),
      web_path: webPath() || "public_html",
      tls_mode: "off",
    };
    if (kind() === "php") {
      body.php = selectedVersion();
      body.php_settings_json = serializeIni(ini());
      body.php_extensions_json = isolated() ? JSON.stringify(extensions()) : "[]";
    } else if (kind() === "static") {
      body.spa_fallback = spa();
    } else {
      const appId = appChoice() ? Number(appChoice()) : null;
      const port = appId === null ? Number(manualPort()) : null;
      if (appId === null && (!Number.isInteger(port) || (port ?? 0) < 1024 || (port ?? 0) > 65535)) {
        setWizardError("Choose an app or enter a local port between 1024 and 65535.");
        return;
      }
      body.app_id = appId;
      body.target_port = port;
    }
    setWizardBusy(true);
    try {
      const created = await api.post<Domain>(`/v1/users/${props.user.id}/domains`, body);
      setWizardDomain(created);
      setWizardStep(2);
      await domainsActions.refetch();
    } catch (failure) {
      setWizardError(apiErrorMessage(failure));
    } finally {
      setWizardBusy(false);
    }
  }

  async function verifyWizardDomain(): Promise<void> {
    const current = wizardLive();
    if (!current) return;
    setWizardError("");
    try {
      await api.post<VerifyResponse>(
        `/v1/users/${props.user.id}/domains/${encodeURIComponent(current.host)}/verify`,
      );
      toast.success(`Verification queued for ${current.host}`);
      await domainsActions.refetch();
    } catch (failure) {
      setWizardError(apiErrorMessage(failure));
    }
  }

  async function finishWizard(): Promise<void> {
    const current = wizardLive();
    if (!current) {
      closeWizard();
      return;
    }
    setWizardError("");
    setWizardBusy(true);
    try {
      if (wizardCertChoice() === "off") {
        await api.patch<Domain>(`/v1/users/${props.user.id}/domains/${encodeURIComponent(current.host)}`, {
          tls_mode: "off",
        });
        toast.success(`${current.host} added without HTTPS; you can enable TLS later.`);
      } else if (wizardCertChoice() === "acme") {
        await api.patch<Domain>(`/v1/users/${props.user.id}/domains/${encodeURIComponent(current.host)}`, {
          tls_mode: wizardRedirect() ? "redirect" : "on",
        });
        toast.success(`Automatic TLS requested for ${current.host}; the helper will issue the certificate once DNS is verified.`);
      } else {
        if (!wizardCertPem().trim() || !wizardKeyPem().trim()) {
          setWizardError("Provide both the certificate PEM and private key PEM.");
          setWizardBusy(false);
          return;
        }
        await api.put<Domain>(
          `/v1/users/${props.user.id}/domains/${encodeURIComponent(current.host)}/tls/custom`,
          { cert_pem: wizardCertPem(), key_pem: wizardKeyPem() },
        );
        if (wizardRedirect()) {
          await api.patch<Domain>(`/v1/users/${props.user.id}/domains/${encodeURIComponent(current.host)}`, {
            tls_mode: "redirect",
          });
        }
        toast.success(`Custom certificate queued for helper validation on ${current.host}.`);
      }
      await domainsActions.refetch();
      closeWizard();
    } catch (failure) {
      setWizardError(apiErrorMessage(failure));
    } finally {
      setWizardBusy(false);
    }
  }

  async function saveCustomCert(clear: boolean): Promise<void> {
    const target = editing();
    if (!target) return;
    setEditCertError("");
    try {
      const updated = await api.put<Domain>(
        `/v1/users/${props.user.id}/domains/${encodeURIComponent(target.host)}/tls/custom`,
        clear
          ? { cert_pem: "", key_pem: "" }
          : { cert_pem: editCertPem(), key_pem: editKeyPem() },
      );
      toast.success(clear ? `Custom certificate removed from ${target.host}` : `Custom certificate queued for ${target.host}`);
      setEditing(updated);
      setEditCertPem("");
      setEditKeyPem("");
      setTlsMode(updated.tls_mode as TlsMode);
      await domainsActions.refetch();
    } catch (failure) {
      setEditCertError(apiErrorMessage(failure));
    }
  }

  function openEdit(domain: Domain): void {
    setEditing(domain);
    setHost(domain.host);
    setKind(domain.target_kind as DomainKind);
    setWebPath(domain.web_path || "public_html");
    setPhpVersion(domain.php || props.user.php || "");
    setIni(parseIni(domain.php_settings_json));
    setExtensions(parseExtensions(domain.php_extensions_json));
    setExtraOpen(false);
    setSpa(domain.spa_fallback);
    setTlsMode(domain.tls_mode as TlsMode);
    setAppChoice(domain.app_id === null ? "" : String(domain.app_id));
    setManualPort(domain.app_id === null && domain.target_port !== null ? String(domain.target_port) : "");
    setFormError("");
    setEditCertPem("");
    setEditKeyPem("");
    setEditCertError("");
    setShowRoute(false);
    setFormOpen(true);
  }

  async function submitDomain(): Promise<void> {
    setFormError("");
    const body: Record<string, unknown> = {
      target_kind: kind(),
      web_path: kind() === "app" ? (webPath() || "public_html") : webPath(),
      tls_mode: tlsMode(),
    };
    if (kind() === "php") {
      body.php = selectedVersion();
      body.php_settings_json = serializeIni(ini());
      body.php_extensions_json = isolated() ? JSON.stringify(extensions()) : "[]";
    } else if (kind() === "static") {
      body.spa_fallback = spa();
    } else {
      const appId = appChoice() ? Number(appChoice()) : null;
      const port = appId === null ? Number(manualPort()) : null;
      if (appId === null && (!Number.isInteger(port) || (port ?? 0) < 1024 || (port ?? 0) > 65535)) {
        setFormError("Choose an app or enter a local port between 1024 and 65535.");
        return;
      }
      body.app_id = appId;
      body.target_port = port;
    }
    try {
      const target = editing();
      if (target) {
        await api.patch<Domain>(`/v1/users/${props.user.id}/domains/${encodeURIComponent(target.host)}`, body);
        toast.success(`Domain ${target.host} updated`);
      } else {
        await api.post<Domain>(`/v1/users/${props.user.id}/domains`, { host: host().trim(), ...body });
        toast.success("Domain binding created; verify its TXT record next");
      }
      setFormOpen(false);
      setEditing(null);
      await domainsActions.refetch();
    } catch (failure) {
      setFormError(apiErrorMessage(failure));
    }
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

  async function addRoute(): Promise<void> {
    const domain = editing();
    if (!domain) return;
    const body: Record<string, unknown> = {
      path_prefix: routePrefix(),
      target_kind: routeKind(),
    };
    if (routeKind() === "app") {
      if (routeApp()) body.app_id = Number(routeApp());
      if (routePort()) body.target_port = Number(routePort());
    } else {
      body.web_path = routeWebPath();
    }
    try {
      await api.post<DomainPathRoute>(
        `/v1/users/${props.user.id}/domains/${encodeURIComponent(domain.host)}/routes`,
        body,
      );
      toast.success(`Route ${routePrefix()} added`);
      setShowRoute(false);
      await routesActions.refetch();
    } catch (failure) {
      setFormError(apiErrorMessage(failure));
    }
  }

  async function deleteRoute(route: DomainPathRoute): Promise<void> {
    const domain = editing();
    if (!domain) return;
    try {
      await api.delete(`/v1/users/${props.user.id}/domains/${encodeURIComponent(domain.host)}/routes/${route.id}`);
      toast.success(`Route ${route.path_prefix} removed`);
      await routesActions.refetch();
    } catch (failure) {
      toast.error(apiErrorMessage(failure));
    }
  }

  function toggleExtension(name: string): void {
    setExtensions((current) =>
      current.includes(name) ? current.filter((item) => item !== name) : [...current, name],
    );
  }

  const targetSummary = (domain: Domain): string => {
    if (domain.target_kind === "php") {
      const settings = Object.keys(parseIni(domain.php_settings_json));
      const exts = parseExtensions(domain.php_extensions_json);
      return `PHP ${domain.php}${exts.length ? ` · +${exts.join(", ")}` : ""}${settings.length ? ` · ${settings.length} INI` : ""}`;
    }
    if (domain.target_kind === "static") return domain.spa_fallback ? "Static · SPA" : "Static";
    return `App :${domain.target_port ?? "—"}`;
  };

  const columns: Column<Domain>[] = [
    { header: "Host", render: (domain) => <strong>{domain.host}</strong> },
    { header: "Type", render: (domain) => <Badge tone="neutral">{domain.target_kind}</Badge> },
    { header: "Web path", render: (domain) => <code class="mono">{domain.web_path}</code> },
    { header: "Target", render: targetSummary },
    { header: "Status", render: (domain) => <Badge tone={domainStatusTone(domain.status)}>{domain.status}</Badge> },
    {
      header: "TLS",
      render: (domain) => (
        <div class="copy-stack">
          <Badge
            tone={
              domain.tls_status === "active"
                ? "good"
                : domain.tls_status === "error"
                  ? "danger"
                  : domain.tls_status === "pending"
                    ? "warn"
                    : "neutral"
            }
          >
            {domain.tls_mode === "off"
              ? "off"
              : `${domain.tls_source === "custom" ? "custom" : "acme"} · ${domain.tls_mode} · ${domain.tls_status}`}
          </Badge>
          <Show when={domain.tls_error}>
            <span class="hint">{domain.tls_error}</span>
          </Show>
          <Show when={domain.tls_expires_at}>
            <span class="hint">expires {formatDate(domain.tls_expires_at)}</span>
          </Show>
        </div>
      ),
    },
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
          <Button type="button" size="sm" variant="secondary" onClick={() => openEdit(domain)}>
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
        subtitle="Hostnames bind to a PHP, static or app target after DNS TXT ownership verification."
        actions={
          <Show when={effective()?.max_domains !== 0}>
            <Button type="button" variant="primary" size="sm" icon={<PlusIcon class="btn-icon" />} onClick={openAdd}>
              Add domain
            </Button>
          </Show>
        }
      >
        <Show when={domains.error}>
          <ErrorBanner message={apiErrorMessage(domains.error)} />
        </Show>
        <Show when={domains()} fallback={<div class="loading">Loading domains…</div>}>
          <DataTable columns={columns} rows={domains() ?? []} empty="No domains bound yet." />
        </Show>
        <p class="hint">
          Point the domain's A/CNAME at this host only after verification. PHP targets use the user's PHP mode; app targets proxy through the user network namespace.
        </p>
      </Card>

      <Modal
        open={wizardOpen()}
        title="Add a domain or subdomain"
        size="lg"
        kicker={`Step ${wizardStep()} of 3`}
        onClose={closeWizard}
      >
        <div class="form">
          <div class="inline-badges" aria-label="Setup steps">
            <Badge tone={wizardStep() === 1 ? "info" : "neutral"}>1 · Domain &amp; target</Badge>
            <Badge tone={wizardStep() === 2 ? "info" : "neutral"}>2 · DNS verification</Badge>
            <Badge tone={wizardStep() === 3 ? "info" : "neutral"}>3 · HTTPS</Badge>
          </div>

          <Show when={wizardStep() === 1}>
            <div class="stack">
              <div class="form-description">
                Choose whether you are adding an APEX domain (example.com) or a subdomain (shop.example.com), then pick
                what should serve it. You can add more hostnames later.
              </div>
              <Field label="Domain type" required>
                <div class="inline-badges" role="radiogroup" aria-label="Domain type">
                  <label class="checkbox">
                    <input
                      type="radio"
                      name="wizard-host-kind"
                      checked={hostKind() === "apex"}
                      onChange={() => setHostKind("apex")}
                    />
                    <span>APEX domain</span>
                  </label>
                  <label class="checkbox">
                    <input
                      type="radio"
                      name="wizard-host-kind"
                      checked={hostKind() === "subdomain"}
                      onChange={() => setHostKind("subdomain")}
                    />
                    <span>Subdomain</span>
                  </label>
                </div>
              </Field>
              <Field
                label={hostKind() === "apex" ? "APEX hostname" : "Subdomain hostname"}
                required
                hint={
                  hostKind() === "apex"
                    ? "Enter the full apex name without www, for example example.com."
                    : "Enter the complete subdomain hostname, for example shop.example.com."
                }
              >
                <TextInput
                  value={host()}
                  placeholder={hostKind() === "apex" ? "example.com" : "shop.example.com"}
                  onInput={(event) => setHost(event.currentTarget.value)}
                />
              </Field>
              <div class="form-grid">
                <div class="form-span">
                  <Field label="Website type" required>
                    <div class="inline-badges" role="radiogroup" aria-label="Website type">
                      <Show when={phpAllowed()}>
                        <label class="checkbox">
                          <input type="radio" name="wizard-kind" checked={kind() === "php"} onChange={() => setKind("php")} />
                          <span>PHP website</span>
                        </label>
                      </Show>
                      <label class="checkbox">
                        <input type="radio" name="wizard-kind" checked={kind() === "static"} onChange={() => setKind("static")} />
                        <span>Static website</span>
                      </label>
                      <Show when={appsAllowed()}>
                        <label class="checkbox">
                          <input type="radio" name="wizard-kind" checked={kind() === "app"} onChange={() => setKind("app")} />
                          <span>App / local port</span>
                        </label>
                      </Show>
                    </div>
                  </Field>
                </div>
                <Show when={kind() !== "app"}>
                  <Field label="Web directory" hint="Relative to the user's home; created automatically if missing.">
                    <TextInput value={webPath()} placeholder="public_html" onInput={(event) => setWebPath(event.currentTarget.value)} />
                  </Field>
                </Show>
                <Show when={kind() === "php"}>
                  <Field label="PHP version" required>
                    <Select value={selectedVersion()} onChange={(event) => setPhpVersion(event.currentTarget.value)}>
                      <For each={phpVersions() ?? []}>
                        {(info) => <option value={info.version}>{info.version}</option>}
                      </For>
                      <Show when={(phpVersions()?.length ?? 0) === 0}>
                        <option value={selectedVersion()}>{selectedVersion()}</option>
                      </Show>
                    </Select>
                  </Field>
                </Show>
                <Show when={kind() === "static"}>
                  <div class="form-span">
                    <ToggleRow
                      label="SPA fallback"
                      description="Serve index.html when no matching file exists."
                      checked={spa()}
                      onChange={setSpa}
                    />
                  </div>
                </Show>
                <Show when={kind() === "app"}>
                  <Field label="Application" hint="Choose a web-enabled app or enter a manual local port.">
                    <Select value={appChoice()} onChange={(event) => setAppChoice(event.currentTarget.value)}>
                      <option value="">— manual local port —</option>
                      <For each={webApps()}>
                        {(app) => (
                          <option value={String(app.id)}>
                            {`${app.name} (:${app.port}) · ${app.enabled ? "enabled" : "stopped"}`}
                          </option>
                        )}
                      </For>
                    </Select>
                  </Field>
                  <Show when={!appChoice()}>
                    <Field label="Local port" hint="TCP port inside the user network namespace (1024-65535).">
                      <TextInput
                        type="number"
                        min={1024}
                        max={65535}
                        value={manualPort()}
                        onInput={(event) => setManualPort(event.currentTarget.value)}
                      />
                    </Field>
                  </Show>
                </Show>
              </div>
            </div>
          </Show>

          <Show when={wizardStep() === 2}>
            <div class="stack">
              <div class="notice">
                <strong>Step 2: publish DNS ownership proof, then verify</strong>
                <span>
                  In your DNS provider create a TXT record with the exact name/value below. Then create an A/AAAA record for
                  this hostname pointing to the hosting server (or a CNAME for a subdomain), and press Verify DNS TXT.
                </span>
              </div>
              <Show when={wizardLive()} fallback={<p class="hint">Loading domain details…</p>}>
                {(domain) => (
                  <div class="stack">
                    <div class="copy-stack">
                      <CopyField label="Ownership TXT record name" value={domain().txt_name} />
                      <CopyField label="Ownership TXT record value" value={domain().txt_value} />
                    </div>
                    <p class="hint">
                      {hostKind() === "apex"
                        ? `Routing: create an A record for @ (or ${domain().host}) pointing to this server's public IPv4, and AAAA if you use IPv6.`
                        : `Routing: create an A/AAAA record for the subdomain label shown in ${domain().host} (or a CNAME to the apex) pointing to this server.`}
                      {" "}Keep the A/CNAME record pointed at this host only after verification succeeds.
                    </p>
                    <div class="inline-badges">
                      <Badge tone={domainStatusTone(domain().status)}>verification: {domain().status}</Badge>
                      <Show when={domain().verified_at}>
                        <span class="hint">verified {formatDate(domain().verified_at)}</span>
                      </Show>
                    </div>
                    <div class="row-actions">
                      <Button type="button" variant="secondary" size="sm" onClick={() => void verifyWizardDomain()}>
                        Verify DNS TXT
                      </Button>
                      <Show when={domain().status === "verified"}>
                        <span class="hint">Ownership verified. Continue to choose HTTPS.</span>
                      </Show>
                    </div>
                  </div>
                )}
              </Show>
            </div>
          </Show>

          <Show when={wizardStep() === 3}>
            <div class="stack">
              <div class="form-description">
                Choose how {wizardLive()?.host ?? "this domain"} serves HTTPS. You can change or replace it later from Edit.
              </div>
              <Field label="HTTPS option" required>
                <div class="inline-badges" role="radiogroup" aria-label="HTTPS option">
                  <label class="checkbox">
                    <input
                      type="radio"
                      name="wizard-cert"
                      checked={wizardCertChoice() === "acme"}
                      onChange={() => setWizardCertChoice("acme")}
                    />
                    <span>Automatic (ACME HTTP-01)</span>
                  </label>
                  <label class="checkbox">
                    <input
                      type="radio"
                      name="wizard-cert"
                      checked={wizardCertChoice() === "custom"}
                      onChange={() => setWizardCertChoice("custom")}
                    />
                    <span>Bring my own certificate</span>
                  </label>
                  <label class="checkbox">
                    <input
                      type="radio"
                      name="wizard-cert"
                      checked={wizardCertChoice() === "off"}
                      onChange={() => setWizardCertChoice("off")}
                    />
                    <span>HTTP only (off)</span>
                  </label>
                </div>
              </Field>
              <Show when={wizardCertChoice() === "acme"}>
                <div class="notice">
                  <strong>Automatic Let's Encrypt certificate</strong>
                  <span>
                    Requires root to have configured <code class="mono">acme_enabled</code>, <code class="mono">acme_email</code>
                    {" "}and the <code class="mono">lego</code> binary, plus public port 80 reaching this hostname. The helper issues
                    the certificate after DNS verification and retries hourly on failure.
                  </span>
                </div>
                <ToggleRow
                  label="Redirect HTTP to HTTPS"
                  description="After the certificate is active, send port 80 visitors to HTTPS."
                  checked={wizardRedirect()}
                  onChange={setWizardRedirect}
                />
              </Show>
              <Show when={wizardCertChoice() === "custom"}>
                <div class="notice">
                  <strong>Bring your own certificate</strong>
                  <span>
                    Paste or choose a PEM certificate bundle and matching private key for this exact hostname. The helper
                    validates key match, hostname coverage and expiry with OpenSSL; custom certificates are not auto-renewed.
                  </span>
                </div>
                <div class="form-grid">
                  <Field label="Certificate file (.pem/.crt)">
                    <input
                      class="input"
                      type="file"
                      accept=".pem,.crt,.cer"
                      onChange={(event) => readPemFile(event.currentTarget, setWizardCertPem, setWizardError)}
                    />
                  </Field>
                  <Field label="Private key file (.key/.pem)">
                    <input
                      class="input"
                      type="file"
                      accept=".pem,.key"
                      onChange={(event) => readPemFile(event.currentTarget, setWizardKeyPem, setWizardError)}
                    />
                  </Field>
                  <div class="form-span">
                    <Field label="Certificate PEM" hint="PEM certificate; include intermediate chain if your CA provides one.">
                      <Textarea
                        rows={4}
                        value={wizardCertPem()}
                        placeholder="-----BEGIN CERTIFICATE-----"
                        onInput={(event) => setWizardCertPem(event.currentTarget.value)}
                      />
                    </Field>
                  </div>
                  <div class="form-span">
                    <Field label="Private key PEM" hint="Matching private key; kept sealed at rest and root-only on disk.">
                      <Textarea
                        rows={4}
                        value={wizardKeyPem()}
                        placeholder="-----BEGIN PRIVATE KEY-----"
                        onInput={(event) => setWizardKeyPem(event.currentTarget.value)}
                      />
                    </Field>
                  </div>
                </div>
                <ToggleRow
                  label="Redirect HTTP to HTTPS"
                  description="Set the domain mode to redirect after the custom certificate is requested."
                  checked={wizardRedirect()}
                  onChange={setWizardRedirect}
                />
              </Show>
              <Show when={wizardCertChoice() === "off"}>
                <p class="hint">
                  The domain will be served over HTTP only for now. You can enable automatic or custom HTTPS later from
                  Edit or the panel API.
                </p>
              </Show>
            </div>
          </Show>

          <Show when={wizardError()}>
            <ErrorBanner message={wizardError()} />
          </Show>
          <div class="modal-actions">
            <Show when={wizardStep() === 1}>
              <Button type="button" variant="secondary" onClick={closeWizard} disabled={wizardBusy()}>Cancel</Button>
              <Button type="button" variant="primary" loading={wizardBusy()} onClick={() => void createWizardDomain()}>
                Create domain &amp; continue
              </Button>
            </Show>
            <Show when={wizardStep() === 2}>
              <Button type="button" variant="secondary" onClick={closeWizard}>Close</Button>
              <Button type="button" variant="primary" onClick={() => { setWizardError(""); setWizardStep(3); }}>
                Continue to HTTPS
              </Button>
            </Show>
            <Show when={wizardStep() === 3}>
              <Button type="button" variant="secondary" onClick={() => { setWizardError(""); setWizardStep(2); }}>
                Back to DNS
              </Button>
              <Button type="button" variant="primary" loading={wizardBusy()} onClick={() => void finishWizard()}>
                Finish setup
              </Button>
            </Show>
          </div>
        </div>
      </Modal>

      <Modal
        open={formOpen()}
        title={editing() ? `Edit ${editing()!.host}` : "Edit domain"}
        onClose={() => {
          setFormOpen(false);
          setEditing(null);
        }}
      >
        <div class="form">
          <div class="form-description">
            Update target routing, per-domain PHP settings, app port, path routes or customer TLS certificate.
          </div>
          <div class="form-grid">

            <div class="form-span">
              <Field label="Website type" required>
                <div class="inline-badges" role="radiogroup" aria-label="Website type">
                  <Show when={phpAllowed()}>
                    <label class="checkbox">
                      <input type="radio" name="domain-kind" checked={kind() === "php"} onChange={() => setKind("php")} />
                      <span>PHP Website</span>
                    </label>
                  </Show>
                  <label class="checkbox">
                    <input type="radio" name="domain-kind" checked={kind() === "static"} onChange={() => setKind("static")} />
                    <span>Static Website</span>
                  </label>
                  <Show when={appsAllowed()}>
                    <label class="checkbox">
                      <input type="radio" name="domain-kind" checked={kind() === "app"} onChange={() => setKind("app")} />
                      <span>App / Local Port</span>
                    </label>
                  </Show>
                </div>
              </Field>
            </div>
            <Field
              label="TLS mode"
              hint="Automatic per-domain certificate via ACME. Redirect applies after the certificate is active."
            >
              <Select value={tlsMode()} onChange={(event) => setTlsMode(event.currentTarget.value as TlsMode)}>
                <option value="off">Off</option>
                <option value="on">Serve HTTPS</option>
                <option value="redirect">Serve HTTPS + redirect HTTP</option>
              </Select>
            </Field>
            <Show when={editing() && editing()!.tls_mode !== "off"}>
              <div class="form-span">
                <p class="hint">
                  TLS status: <strong>{editing()!.tls_status}</strong>
                  {editing()!.tls_expires_at ? ` · expires ${formatDate(editing()!.tls_expires_at)}` : ""}
                  {editing()!.tls_error ? ` · ${editing()!.tls_error}` : ""}
                </p>
              </div>
            </Show>
            <Show when={kind() !== "app"}>
              <Field label="Directory" hint="Relative to the user's home.">
                <TextInput value={webPath()} placeholder="public_html" onInput={(event) => setWebPath(event.currentTarget.value)} />
              </Field>
            </Show>
            <Show when={kind() === "php"}>
              <Field label="PHP Version" required>
                <Select value={selectedVersion()} onChange={(event) => setPhpVersion(event.currentTarget.value)}>
                  <For each={phpVersions() ?? []}>
                    {(info) => <option value={info.version}>{info.version}</option>}
                  </For>
                  <Show when={(phpVersions()?.length ?? 0) === 0}>
                    <option value={selectedVersion()}>{selectedVersion()}</option>
                  </Show>
                </Select>
              </Field>
              <div class="form-span">
                <Button type="button" variant="secondary" size="sm" onClick={() => setExtraOpen(!extraOpen())}>
                  {extraOpen() ? "Hide" : "Show"} INI Settings &amp; Extensions
                </Button>
              </div>
              <Show when={extraOpen()}>
                <div class="form-span stack">
                  <h4>INI Settings &amp; Extensions</h4>
                  <p class="hint">
                    Mode: <strong>{effective()?.php_mode ?? "shared"}</strong>.
                    {isolated()
                      ? " Toggle approved per-domain extensions; the helper writes the isolated PHP_INI_SCAN_DIR file."
                      : " Shared mode uses globally enabled extensions; per-domain extension overrides are disabled."}
                  </p>
                  <p class="hint">
                    Globally enabled: {(selectedInfo()?.global_extensions ?? []).join(", ") || "—"}
                  </p>
                  <Show when={isolated()}>
                    <div class="inline-badges">
                      <For each={selectedInfo()?.approved_extensions ?? []}>
                        {(ext) => (
                          <label class="checkbox">
                            <input type="checkbox" checked={extensions().includes(ext)} onChange={() => toggleExtension(ext)} />
                            <span>{ext}</span>
                          </label>
                        )}
                      </For>
                    </div>
                  </Show>
                  <div class="form-grid">
                    <Field label="memory_limit"><TextInput value={ini().memory_limit} placeholder="256M" onInput={(event) => setIni({ ...ini(), memory_limit: event.currentTarget.value })} /></Field>
                    <Field label="max_execution_time"><TextInput value={ini().max_execution_time} placeholder="60" onInput={(event) => setIni({ ...ini(), max_execution_time: event.currentTarget.value })} /></Field>
                    <Field label="upload_max_filesize"><TextInput value={ini().upload_max_filesize} placeholder="64M" onInput={(event) => setIni({ ...ini(), upload_max_filesize: event.currentTarget.value })} /></Field>
                    <Field label="post_max_size"><TextInput value={ini().post_max_size} placeholder="64M" onInput={(event) => setIni({ ...ini(), post_max_size: event.currentTarget.value })} /></Field>
                    <Field label="display_errors"><TextInput value={ini().display_errors} placeholder="Off" onInput={(event) => setIni({ ...ini(), display_errors: event.currentTarget.value })} /></Field>
                    <Field label="max_input_vars"><TextInput value={ini().max_input_vars} placeholder="1000" onInput={(event) => setIni({ ...ini(), max_input_vars: event.currentTarget.value })} /></Field>
                    <Field label="date.timezone"><TextInput value={ini().timezone} placeholder="UTC" onInput={(event) => setIni({ ...ini(), timezone: event.currentTarget.value })} /></Field>
                  </div>
                </div>
              </Show>
            </Show>
            <Show when={kind() === "static"}>
              <div class="form-span">
                <ToggleRow
                  label="SPA Fallback"
                  description="Serve index.html when no file matches."
                  checked={spa()}
                  onChange={setSpa}
                />
              </div>
            </Show>
            <Show when={kind() === "app"}>
              <Field label="Application" hint="Choose a web-enabled app or use a manual local port.">
                <Select value={appChoice()} onChange={(event) => setAppChoice(event.currentTarget.value)}>
                  <option value="">— manual local port —</option>
                  <For each={webApps()}>
                    {(app) => (
                      <option value={String(app.id)}>
                        {`${app.name} (:${app.port}) · ${app.enabled ? "enabled" : "stopped"}`}
                      </option>
                    )}
                  </For>
                </Select>
              </Field>
              <Show when={!appChoice()}>
                <Field label="Local port" hint="TCP port inside the user's network namespace (1024-65535).">
                  <TextInput type="number" min={1024} max={65535} value={manualPort()} onInput={(event) => setManualPort(event.currentTarget.value)} />
                </Field>
              </Show>
            </Show>
          </div>

          <Show when={editing()}>
            <div class="stack">
              <div class="row-actions">
                <strong>Path routes</strong>
                <Button type="button" size="sm" variant="secondary" onClick={() => setShowRoute(!showRoute())}>
                  + Add Path Route
                </Button>
              </div>
              <For each={routes() ?? []}>
                {(route) => (
                  <div class="inline-badges">
                    <code class="mono">{route.path_prefix}</code>
                    <Badge tone="neutral">{route.target_kind}</Badge>
                    <span>{route.target_kind === "app" ? `:${route.target_port ?? "—"}` : route.web_path}</span>
                    <Button type="button" size="sm" variant="danger" onClick={() => void deleteRoute(route)}>Delete</Button>
                  </div>
                )}
              </For>
              <Show when={showRoute()}>
                <div class="form-grid">
                  <Field label="Path prefix"><TextInput value={routePrefix()} placeholder="/api/" onInput={(event) => setRoutePrefix(event.currentTarget.value)} /></Field>
                  <Field label="Route type">
                    <Select value={routeKind()} onChange={(event) => setRouteKind(event.currentTarget.value as "app" | "static")}>
                      <option value="app">App</option>
                      <option value="static">Static</option>
                    </Select>
                  </Field>
                  <Show when={routeKind() === "app"}>
                    <Field label="App">
                      <Select value={routeApp()} onChange={(event) => setRouteApp(event.currentTarget.value)}>
                        <option value="">— manual port —</option>
                        <For each={webApps()}>{(app) => <option value={String(app.id)}>{app.name}</option>}</For>
                      </Select>
                    </Field>
                    <Show when={!routeApp()}>
                      <Field label="Target port"><TextInput type="number" value={routePort()} onInput={(event) => setRoutePort(event.currentTarget.value)} /></Field>
                    </Show>
                  </Show>
                  <Show when={routeKind() === "static"}>
                    <Field label="Static directory"><TextInput value={routeWebPath()} placeholder="api_public" onInput={(event) => setRouteWebPath(event.currentTarget.value)} /></Field>
                  </Show>
                  <div class="form-span">
                    <Button type="button" size="sm" variant="primary" onClick={() => void addRoute()}>Add route</Button>
                  </div>
                </div>
              </Show>
            </div>
          </Show>

          <Show when={editing()}>
            <div class="stack">
              <div class="row-actions">
                <strong>Customer certificate (bring your own TLS)</strong>
                <Badge tone={editing()!.tls_source === "custom" ? "info" : "neutral"}>
                  source: {editing()!.tls_source}
                </Badge>
              </div>
              <p class="hint">
                Upload a PEM certificate (chain allowed) and matching private key. The panel seals the bundle in SQLite;
                the root helper validates expiry, hostname and key match with OpenSSL before activating it. Custom
                certificates override ACME and are not auto-renewed.
              </p>
              <div class="form-grid">
                <Field label="Certificate file (.pem/.crt)">
                  <input
                    class="input"
                    type="file"
                    accept=".pem,.crt,.cer"
                    onChange={(event) => readPemFile(event.currentTarget, setEditCertPem, setEditCertError)}
                  />
                </Field>
                <Field label="Private key file (.key/.pem)">
                  <input
                    class="input"
                    type="file"
                    accept=".pem,.key"
                    onChange={(event) => readPemFile(event.currentTarget, setEditKeyPem, setEditCertError)}
                  />
                </Field>
                <div class="form-span">
                  <Field label="Certificate PEM" hint="Paste PEM text or choose a file above.">
                    <Textarea
                      rows={4}
                      value={editCertPem()}
                      placeholder="-----BEGIN CERTIFICATE-----"
                      onInput={(event) => setEditCertPem(event.currentTarget.value)}
                    />
                  </Field>
                </div>
                <div class="form-span">
                  <Field label="Private key PEM" hint="Never share this key; it is stored sealed and root-only on disk.">
                    <Textarea
                      rows={4}
                      value={editKeyPem()}
                      placeholder="-----BEGIN PRIVATE KEY-----"
                      onInput={(event) => setEditKeyPem(event.currentTarget.value)}
                    />
                  </Field>
                </div>
              </div>
              <Show when={editCertError()}>
                <ErrorBanner message={editCertError()} />
              </Show>
              <div class="row-actions">
                <Button
                  type="button"
                  size="sm"
                  variant="primary"
                  disabled={!editCertPem().trim() || !editKeyPem().trim()}
                  onClick={() => void saveCustomCert(false)}
                >
                  Upload custom certificate
                </Button>
                <Button
                  type="button"
                  size="sm"
                  variant="secondary"
                  onClick={() => void saveCustomCert(true)}
                >
                  Remove custom certificate
                </Button>
              </div>
            </div>
          </Show>

          <Show when={formError()}>
            <ErrorBanner message={formError()} />
          </Show>
          <div class="modal-actions">
            <Button type="button" variant="secondary" onClick={() => { setFormOpen(false); setEditing(null); }}>Cancel</Button>
            <Button type="button" variant="primary" onClick={() => void submitDomain()}>
              {editing() ? "Save changes" : "Add domain"}
            </Button>
          </div>
        </div>
      </Modal>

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
