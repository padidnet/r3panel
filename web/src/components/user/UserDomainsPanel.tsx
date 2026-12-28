import { For, Show, createResource, createSignal } from "solid-js";
import { Button } from "../ui/Button";
import { ConfirmDialog } from "../ui/ConfirmDialog";
import { CopyField } from "../ui/CopyField";
import { Badge, Card, ErrorBanner } from "../ui/Feedback";
import { DataTable, type Column } from "../ui/DataTable";
import { Field, Select, TextInput, ToggleRow } from "../ui/Inputs";
import { Modal } from "../ui/Modal";
import { PlusIcon } from "../ui/Icons";
import { toast } from "../ui/Toast";
import { api, apiErrorMessage } from "../../lib/api";
import { domainStatusTone, formatDate } from "../../lib/format";
import type { App, Domain, DomainPathRoute, PhpVersion, User, UserLimits, VerifyResponse } from "../../lib/types";

type DomainKind = "php" | "static" | "app";
type TlsMode = "off" | "on" | "redirect";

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

  function openAdd(): void {
    setEditing(null);
    setHost("");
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
    setShowRoute(false);
    setFormOpen(true);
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
            {domain.tls_mode === "off" ? "off" : `${domain.tls_mode} · ${domain.tls_status}`}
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
        open={formOpen()}
        title={editing() ? `Edit ${editing()!.host}` : "Add domain"}
        onClose={() => {
          setFormOpen(false);
          setEditing(null);
        }}
      >
        <div class="form">
          <div class="form-description">
            {editing() ? "Update target routing, per-domain PHP settings or app port." : "Create the printed TXT record, then verify the domain before pointing DNS traffic here."}
          </div>
          <div class="form-grid">
            <Show when={!editing()}>
              <Field label="Hostname" required>
                <TextInput value={host()} placeholder="shop.example.com" onInput={(event) => setHost(event.currentTarget.value)} />
              </Field>
            </Show>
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
