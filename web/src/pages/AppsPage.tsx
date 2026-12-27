import { Show } from "solid-js";
import { PageHeader } from "../components/ui/Feedback";
import { UserAppsPanel } from "../components/user/UserAppsPanel";
import { currentUser } from "../lib/session";

export function AppsPage() {
  return (
    <Show when={currentUser()}>
      {(user) => (
        <div class="stack">
          <PageHeader title="Apps" subtitle="Manage long-running apps and web ports for your hosting account." />
          <UserAppsPanel user={user()} />
        </div>
      )}
    </Show>
  );
}
