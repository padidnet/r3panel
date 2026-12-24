import { createSignal } from "solid-js";
import { Button } from "../components/ui/Button";
import { ErrorBanner } from "../components/ui/Feedback";
import { Field, TextInput } from "../components/ui/Inputs";
import { Logo } from "../components/Logo";
import { apiErrorMessage } from "../lib/api";
import { branding } from "../lib/branding";
import { login } from "../lib/session";

export function LoginPage() {
  const [username, setUsername] = createSignal("");
  const [password, setPassword] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal("");

  async function submit(event: SubmitEvent): Promise<void> {
    event.preventDefault();
    if (!username().trim() || !password()) {
      setError("Enter your username and password.");
      return;
    }
    setBusy(true);
    setError("");
    try {
      await login(username().trim(), password());
    } catch (failure) {
      setError(apiErrorMessage(failure));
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
            <h1>{branding().title}</h1>
            <p>{branding().description || "Sign in to manage your hosting account."}</p>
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
        {error() && <ErrorBanner message={error()} />}
        <Button type="submit" variant="primary" loading={busy()}>
          Sign in
        </Button>
        <p class="login-note">
          The panel is served over HTTPS and uses a secure, HttpOnly session cookie.
        </p>
      </form>
    </div>
  );
}
