import { Show } from "solid-js";
import { PageHeader } from "../components/ui/Feedback";
import { UserDomainsPanel } from "../components/user/UserDomainsPanel";
import { currentUser } from "../lib/session";

export function DomainsPage() {
  const user = () => currentUser();
  return (
    <Show when={user()} fallback={<div class="loading">Loading account…</div>}>
      {(account) => (
        <div class="stack">
          <PageHeader
            title="Domains"
            subtitle="Hostnames, document roots and DNS ownership verification."
          />
          <UserDomainsPanel user={account()} />
        </div>
      )}
    </Show>
  );
}
