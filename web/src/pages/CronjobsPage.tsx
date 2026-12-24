import { Show } from "solid-js";
import { PageHeader } from "../components/ui/Feedback";
import { UserCronPanel } from "../components/user/UserCronPanel";
import { currentUser } from "../lib/session";

export function CronjobsPage() {
  const user = () => currentUser();
  return (
    <Show when={user()} fallback={<div class="loading">Loading account…</div>}>
      {(account) => (
        <div class="stack">
          <PageHeader
            title="Cronjobs"
            subtitle="Scheduled commands dispatched inside your systemd slice."
          />
          <UserCronPanel user={account()} />
        </div>
      )}
    </Show>
  );
}
