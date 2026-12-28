import { Show } from "solid-js";
import { PageHeader } from "../components/ui/Feedback";
import { UserAccountPanel } from "../components/user/UserAccountPanel";
import { UserLimitsPanel } from "../components/user/UserLimitsPanel";
import { UserBackupsPanel } from "../components/user/UserBackupsPanel";
import { UserUsagePanel } from "../components/user/UserUsagePanel";
import { currentUser, refreshMe } from "../lib/session";

export function AccountPage() {
  const user = () => currentUser();
  return (
    <Show when={user()} fallback={<div class="loading">Loading account…</div>}>
      {(account) => (
        <div class="stack">
          <PageHeader
            title="Account"
            subtitle="Profile, limits and bandwidth for your hosting account."
          />
          <UserAccountPanel user={account()} onChanged={refreshMe} />
          <UserLimitsPanel user={account()} onChanged={refreshMe} />
          <UserUsagePanel user={account()} />
          <UserBackupsPanel user={account()} />
        </div>
      )}
    </Show>
  );
}
