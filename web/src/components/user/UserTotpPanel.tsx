import { For, Show, createResource, createSignal } from "solid-js";
import { Button } from "../ui/Button";
import { Badge, Card, ErrorBanner } from "../ui/Feedback";
import { CopyField } from "../ui/CopyField";
import { Field, TextInput } from "../ui/Inputs";
import { Modal } from "../ui/Modal";
import { toast } from "../ui/Toast";
import { api, apiErrorMessage } from "../../lib/api";
import type { TotpRecoveryCodes, TotpSetup, TotpStatus } from "../../lib/types";

export function UserTotpPanel() {
  const [status, statusActions] = createResource(() => api.get<TotpStatus>("/v1/auth/totp"));
  const [setup, setSetup] = createSignal<TotpSetup | null>(null);
  const [code, setCode] = createSignal("");
  const [err, setErr] = createSignal("");
  const [recoveryCodes, setRecoveryCodes] = createSignal<string[] | null>(null);
  const [disableOpen, setDisableOpen] = createSignal(false);
  const [password, setPassword] = createSignal("");
  const [disableCode, setDisableCode] = createSignal("");

  async function startSetup(): Promise<void> {
    setErr("");
    try {
      const result = await api.post<TotpSetup>("/v1/auth/totp/setup", {});
      setSetup(result);
      setCode("");
      await statusActions.refetch();
    } catch (failure) {
      toast.error(apiErrorMessage(failure));
    }
  }

  async function enable(): Promise<void> {
    setErr("");
    try {
      const result = await api.post<TotpRecoveryCodes>("/v1/auth/totp/enable", { code: code().trim() });
      setSetup(null);
      setRecoveryCodes(result.recovery_codes);
      await statusActions.refetch();
    } catch (failure) {
      setErr(apiErrorMessage(failure));
    }
  }

  async function disable(): Promise<void> {
    setErr("");
    try {
      await api.post("/v1/auth/totp/disable", {
        password: password(),
        code: disableCode().trim(),
      });
      setDisableOpen(false);
      setPassword("");
      setDisableCode("");
      toast.success("Two-factor authentication disabled");
      await statusActions.refetch();
    } catch (failure) {
      setErr(apiErrorMessage(failure));
    }
  }

  return (
    <Card
      title="Two-factor authentication"
      subtitle="Require a 6-digit TOTP code from an authenticator app at panel login."
      actions={
        <Show when={status()}>
          {(current) => (
            <Show
              when={current().enabled}
              fallback={
                <Button type="button" size="sm" variant="primary" onClick={() => void startSetup()}>
                  {current().pending ? "Restart setup" : "Set up TOTP"}
                </Button>
              }
            >
              <Button type="button" size="sm" variant="secondary" onClick={() => { setErr(""); setDisableOpen(true); }}>
                Disable TOTP
              </Button>
            </Show>
          )}
        </Show>
      }
    >
      <Show when={status.error}>
        <ErrorBanner message={apiErrorMessage(status.error)} />
      </Show>
      <Show when={status()} fallback={<div class="loading">Loading two-factor status…</div>}>
        {(current) => (
          <dl class="key-value-grid">
            <div class="key-value">
              <dt>Status</dt>
              <dd>
                <Badge tone={current().enabled ? "good" : "neutral"}>
                  {current().enabled ? "enabled" : current().pending ? "pending confirmation" : "disabled"}
                </Badge>
              </dd>
            </div>
            <div class="key-value"><dt>Recovery codes</dt><dd>{current().enabled ? current().recovery_codes_remaining : "—"}</dd></div>
          </dl>
        )}
      </Show>

      <Modal
        open={setup() !== null}
        title="Set up authenticator app"
        onClose={() => { setSetup(null); setErr(""); }}
      >
        <Show when={setup()}>
          {(pending) => (
            <div class="stack">
              <p class="hint">
                Add this secret to your authenticator app, then enter the current 6-digit code to confirm.
              </p>
              <CopyField label="Secret" value={pending().secret} />
              <CopyField label="Authenticator URI" value={pending().otpauth_uri} />
              <Field label="6-digit code" required>
                <TextInput
                  value={code()}
                  inputMode="numeric"
                  maxLength={6}
                  autocomplete="one-time-code"
                  placeholder="123456"
                  onInput={(event) => setCode(event.currentTarget.value)}
                />
              </Field>
              <Show when={err()}>
                <ErrorBanner message={err()} />
              </Show>
              <div class="modal-actions">
                <Button type="button" variant="secondary" onClick={() => { setSetup(null); setErr(""); }}>Cancel</Button>
                <Button type="button" variant="primary" disabled={code().trim().length === 0} onClick={() => void enable()}>
                  Enable TOTP
                </Button>
              </div>
            </div>
          )}
        </Show>
      </Modal>

      <Modal
        open={recoveryCodes() !== null}
        title="Recovery codes"
        onClose={() => setRecoveryCodes(null)}
      >
        <div class="stack">
          <ErrorBanner message="Store these one-time recovery codes somewhere safe. They are shown only once." />
          <CopyField label="All recovery codes" value={(recoveryCodes() ?? []).join("  ")} />
          <div class="chip-list">
            <For each={recoveryCodes() ?? []}>
              {(value) => <code class="chip mono">{value}</code>}
            </For>
          </div>
          <div class="modal-actions">
            <Button type="button" variant="primary" onClick={() => setRecoveryCodes(null)}>Done</Button>
          </div>
        </div>
      </Modal>

      <Modal
        open={disableOpen()}
        title="Disable two-factor authentication"
        onClose={() => { setDisableOpen(false); setErr(""); }}
      >
        <div class="stack">
          <Field label="Current password" required>
            <TextInput
              type="password"
              autocomplete="current-password"
              value={password()}
              onInput={(event) => setPassword(event.currentTarget.value)}
            />
          </Field>
          <Field label="TOTP or recovery code" required>
            <TextInput
              value={disableCode()}
              autocomplete="one-time-code"
              onInput={(event) => setDisableCode(event.currentTarget.value)}
            />
          </Field>
          <Show when={err()}>
            <ErrorBanner message={err()} />
          </Show>
          <div class="modal-actions">
            <Button type="button" variant="secondary" onClick={() => { setDisableOpen(false); setErr(""); }}>Cancel</Button>
            <Button
              type="button"
              variant="danger"
              disabled={password().length === 0 || disableCode().trim().length === 0}
              onClick={() => void disable()}
            >
              Disable TOTP
            </Button>
          </div>
        </div>
      </Modal>
    </Card>
  );
}
