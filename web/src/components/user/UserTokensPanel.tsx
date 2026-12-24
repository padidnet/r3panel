import { For, Show, createResource, createSignal } from "solid-js";
import { Button } from "../ui/Button";
import { ConfirmDialog } from "../ui/ConfirmDialog";
import { CopyField } from "../ui/CopyField";
import { Badge, Card, ErrorBanner } from "../ui/Feedback";
import { DataTable, type Column } from "../ui/DataTable";
import { Checkbox, Field, TextInput } from "../ui/Inputs";
import { Modal } from "../ui/Modal";
import { PlusIcon } from "../ui/Icons";
import { toast } from "../ui/Toast";
import { api, apiErrorMessage } from "../../lib/api";
import { formatDate } from "../../lib/format";
import type { ApiToken, ApiTokenCreated } from "../../lib/types";

const allScopes = [
  "files:read",
  "files:write",
  "account:read",
  "account:write",
  "admin:read",
  "admin:write",
] as const;

export function UserTokensPanel() {
  const [tokens, tokensActions] = createResource(() => api.get<ApiToken[]>("/v1/auth/tokens"));
  const [createOpen, setCreateOpen] = createSignal(false);
  const [name, setName] = createSignal("");
  const [scopes, setScopes] = createSignal<string[]>([]);
  const [expires, setExpires] = createSignal("");
  const [error, setError] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  const [created, setCreated] = createSignal<ApiTokenCreated | null>(null);
  const [revoking, setRevoking] = createSignal<ApiToken | null>(null);

  function resetCreate(): void {
    setName("");
    setScopes([]);
    setExpires("");
    setError("");
    setBusy(false);
  }

  function toggleScope(scope: string, checked: boolean): void {
    setScopes(checked ? [...new Set([...scopes(), scope])] : scopes().filter((item) => item !== scope));
  }

  async function createToken(event: SubmitEvent): Promise<void> {
    event.preventDefault();
    if (!name().trim()) {
      setError("Token name is required.");
      return;
    }
    if (scopes().length === 0) {
      setError("Select at least one scope.");
      return;
    }
    const payload: Record<string, unknown> = { name: name().trim(), scopes: scopes() };
    if (expires().trim() !== "") {
      const milliseconds = Date.parse(expires());
      if (!Number.isFinite(milliseconds)) {
        setError("Enter a valid expiry date and time.");
        return;
      }
      payload.expires_at = Math.floor(milliseconds / 1000);
    }
    setBusy(true);
    setError("");
    try {
      const token = await api.post<ApiTokenCreated>("/v1/auth/tokens", payload);
      setCreated(token);
      setCreateOpen(false);
      resetCreate();
      toast.success("API token created; copy the secret now");
      await tokensActions.refetch();
    } catch (failure) {
      setError(apiErrorMessage(failure));
    } finally {
      setBusy(false);
    }
  }

  async function revokeToken(): Promise<void> {
    const target = revoking();
    if (!target) return;
    await api.delete(`/v1/auth/tokens/${target.id}`);
    toast.success(`Token ${target.name} revoked`);
    setRevoking(null);
    await tokensActions.refetch();
  }

  const columns: Column<ApiToken>[] = [
    { header: "ID", render: (token) => <code class="mono">{token.id}</code> },
    { header: "Name", render: (token) => <strong>{token.name}</strong> },
    {
      header: "Scopes",
      render: (token) => (
        <span class="chip-list">
          <For each={token.scopes}>{(scope) => <Badge tone="info">{scope}</Badge>}</For>
        </span>
      ),
    },
    { header: "Created", render: (token) => formatDate(token.created_at) },
    { header: "Expires", render: (token) => formatDate(token.expires_at) },
    { header: "Last used", render: (token) => formatDate(token.last_used_at) },
    {
      header: "",
      render: (token) => (
        <Button type="button" size="sm" variant="danger" onClick={() => setRevoking(token)}>
          Revoke
        </Button>
      ),
    },
  ];

  return (
    <div class="stack">
      <Card
        title="API tokens"
        subtitle="Scoped secrets for JSON API and Dufs/WebDAV automation. Token management requires a password session."
        actions={
          <Button
            type="button"
            variant="primary"
            size="sm"
            icon={<PlusIcon class="btn-icon" />}
            onClick={() => {
              resetCreate();
              setCreateOpen(true);
            }}
          >
            Create token
          </Button>
        }
      >
        <Show when={tokens.error}>
          <ErrorBanner message={apiErrorMessage(tokens.error)} />
        </Show>
        <Show when={tokens()} fallback={<div class="loading">Loading API tokens…</div>}>
          <DataTable columns={columns} rows={tokens() ?? []} empty="No API tokens created." />
        </Show>
        <p class="hint">
          Secrets are shown once and stored hashed. Tokens cannot create other tokens, log out sessions or change passwords.
        </p>
      </Card>

      <Modal
        open={createOpen()}
        title="Create API token"
        onClose={() => {
          if (!busy()) setCreateOpen(false);
        }}
      >
        <form class="form" onSubmit={(event) => void createToken(event)}>
          <Field label="Token name" required>
            <TextInput
              value={name()}
              onInput={(event) => setName(event.currentTarget.value)}
              placeholder="deploy"
            />
          </Field>
          <Field label="Scopes" required hint="The token can only do what its scopes and the owning account allow.">
            <div class="checkbox-grid">
              <For each={allScopes}>
                {(scope) => (
                  <Checkbox
                    label={scope}
                    checked={scopes().includes(scope)}
                    onChange={(checked) => toggleScope(scope, checked)}
                  />
                )}
              </For>
            </div>
          </Field>
          <Field label="Expires at" hint="Optional local date and time; leave blank for no expiry.">
            <TextInput
              type="datetime-local"
              value={expires()}
              onInput={(event) => setExpires(event.currentTarget.value)}
            />
          </Field>
          <Show when={error()}>
            <ErrorBanner message={error()} />
          </Show>
          <div class="modal-actions">
            <Button type="button" variant="secondary" onClick={() => setCreateOpen(false)} disabled={busy()}>
              Cancel
            </Button>
            <Button type="submit" variant="primary" loading={busy()} icon={<PlusIcon class="btn-icon" />}>
              Create token
            </Button>
          </div>
        </form>
      </Modal>

      <Modal
        open={created() !== null}
        title="New API token"
        onClose={() => setCreated(null)}
      >
        <Show when={created()}>
          {(token) => (
            <div class="stack">
              <p class="notice">Copy this secret now. It is shown only once and cannot be recovered later.</p>
              <CopyField label="Token secret" value={token().token} />
              <div class="modal-actions">
                <Button type="button" variant="primary" onClick={() => setCreated(null)}>
                  Done
                </Button>
              </div>
            </div>
          )}
        </Show>
      </Modal>

      <ConfirmDialog
        open={revoking() !== null}
        title="Revoke API token"
        message={`Revoke token ${revoking()?.name ?? ""}? Requests using it fail immediately.`}
        confirmLabel="Revoke token"
        danger
        onConfirm={revokeToken}
        onClose={() => setRevoking(null)}
      />
    </div>
  );
}
