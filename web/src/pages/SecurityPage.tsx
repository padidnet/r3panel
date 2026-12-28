import { Show } from "solid-js";
import { PageHeader } from "../components/ui/Feedback";
import { UserKeysPanel } from "../components/user/UserKeysPanel";
import { UserTokensPanel } from "../components/user/UserTokensPanel";
import { UserTotpPanel } from "../components/user/UserTotpPanel";
import { currentUser } from "../lib/session";

export function SecurityPage() {
  const user = () => currentUser();
  return (
    <Show when={user()} fallback={<div class="loading">Loading account…</div>}>
      {(account) => (
        <div class="stack">
          <PageHeader
            title="Security"
            subtitle="SSH keys, API tokens and two-factor authentication for your account."
          />
          <UserKeysPanel user={account()} />
          <UserTotpPanel />
          <UserTokensPanel />
        </div>
      )}
    </Show>
  );
}
