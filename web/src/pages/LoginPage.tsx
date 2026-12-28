import { useNavigate } from "@solidjs/router";
import { createSignal } from "solid-js";
import { Button } from "../components/ui/Button";
import { ErrorBanner } from "../components/ui/Feedback";
import { Field, TextInput } from "../components/ui/Inputs";
import { LoginIcon, UserPlusIcon } from "../components/ui/Icons";
import { Logo } from "../components/Logo";
import { ApiError, apiErrorMessage } from "../lib/api";
import { branding } from "../lib/branding";
import { roleBase } from "../lib/role";
import { currentUser, login } from "../lib/session";

export function LoginPage(props: { addAccount?: boolean }) {
  const navigate = useNavigate();
  const [username, setUsername] = createSignal("");
  const [password, setPassword] = createSignal("");
  const [totpCode, setTotpCode] = createSignal("");
  const [needTotp, setNeedTotp] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal("");

  async function submit(event: SubmitEvent): Promise<void> {
    event.preventDefault();
    if (!username().trim() || !password()) {
      setError("Enter your username and password.");
      return;
    }
    if (needTotp() && !totpCode().trim()) {
      setError("Enter the 6-digit code from your authenticator app.");
      return;
    }
    setBusy(true);
    setError("");
    try {
      await login(username().trim(), password(), needTotp() ? totpCode().trim() : undefined);
      const account = currentUser();
      if (account) {
        const targetRole = account.role === "root" ? "root" : "user";
        const suffix = targetRole === "root" ? "/dashboard" : "/account";
        navigate(`${roleBase(targetRole, account.username)}${suffix}`, { replace: true });
      }
    } catch (failure) {
      if (failure instanceof ApiError && failure.code === "totp_required") {
        setNeedTotp(true);
        setError("Enter the 6-digit code from your authenticator app.");
      } else {
        setError(apiErrorMessage(failure));
      }
    } finally {
      setBusy(false);
    }
  }

  return (
    <div class="login-screen">
      <form class="login-card" onSubmit={(event) => void submit(event)}>
        <div class="login-brand">
          <span class="brand-mark login-brand-mark">
            <Logo class="login-logo" />
          </span>
          <div>
            <h1>{props.addAccount ? "Add account" : branding().title}</h1>
            <p>
              {props.addAccount
                ? "Sign in to keep another account in this browser."
                : branding().description || "Sign in to manage your hosting account."}
            </p>
          </div>
        </div>
        <Field label="Username" required>
          <TextInput
            name="username"
            autocomplete="username"
            value={username()}
            onInput={(event) => setUsername(event.currentTarget.value)}
            placeholder="your username"
            autofocus
          />
        </Field>
        <Field label="Password" required>
          <TextInput
            name="password"
            type="password"
            autocomplete="current-password"
            value={password()}
            onInput={(event) => setPassword(event.currentTarget.value)}
            placeholder="your password"
          />
        </Field>
        {needTotp() && (
          <Field label="Authenticator code" required>
            <TextInput
              name="totp_code"
              inputMode="numeric"
              autocomplete="one-time-code"
              maxLength={32}
              value={totpCode()}
              onInput={(event) => setTotpCode(event.currentTarget.value)}
              placeholder="123456 or recovery code"
            />
          </Field>
        )}
        {error() && <ErrorBanner message={error()} />}
        <Button
          type="submit"
          variant="primary"
          loading={busy()}
          icon={props.addAccount ? <UserPlusIcon /> : <LoginIcon />}
        >
          {props.addAccount ? "Add account" : "Sign in"}
        </Button>
        <p class="login-note">
          The panel is served over HTTPS and uses secure, HttpOnly session cookies. Saved
          accounts stay signed in on this browser and open in their own tabs.
        </p>
      </form>
    </div>
  );
}
