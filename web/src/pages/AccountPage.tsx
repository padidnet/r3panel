import { Show } from "solid-js";
import { PageHeader } from "../components/ui/Feedback";
import { UserAccountPanel } from "../components/user/UserAccountPanel";
import { UserLimitsPanel } from "../components/user/UserLimitsPanel";
import { currentUser, refreshMe } from "../lib/session";

export function AccountPage() {
  const user = () => currentUser();
  return (
    <Show when={user()} fallback={<div class="loading">Loading account…</div>}>
      {(account) => (
        <div class="stack">
          <PageHeader
            title="Account"
            subtitle="Profile, limits, bandwidth and password settings."
          />
          <UserAccountPanel user={account()} isSelf={true} onChanged={refreshMe} />
          <UserLimitsPanel user={account()} onChanged={refreshMe} />
        </div>
      )}
    </Show>
  );
}
