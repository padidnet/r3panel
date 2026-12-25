import { Show } from "solid-js";
import { PageHeader } from "../components/ui/Feedback";
import { UserKeysPanel } from "../components/user/UserKeysPanel";
import { UserTokensPanel } from "../components/user/UserTokensPanel";
import { currentUser } from "../lib/session";

export function SecurityPage() {
  const user = () => currentUser();
  return (
    <Show when={user()} fallback={<div class="loading">Loading account…</div>}>
      {(account) => (
        <div class="stack">
          <PageHeader
            title="Security"
            subtitle="SSH keys and API tokens for your account."
          />
          <UserKeysPanel user={account()} />
          <UserTokensPanel />
        </div>
      )}
    </Show>
  );
}
