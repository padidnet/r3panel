import { Show } from "solid-js";
import { PageHeader } from "../components/ui/Feedback";
import { ExternalLinkIcon } from "../components/ui/Icons";
import { UserDatabasesPanel } from "../components/user/UserDatabasesPanel";
import { currentUser } from "../lib/session";
import { withBase } from "../lib/base";

export function DatabasesPage() {
  const user = () => currentUser();
  return (
    <Show when={user()} fallback={<div class="loading">Loading account…</div>}>
      {(account) => (
        <div class="stack">
          <PageHeader
            title="Databases"
            subtitle={`MariaDB databases owned by ${account().username}.`}
            actions={
              <a
                class="btn btn-secondary btn-sm btn-external"
                href={withBase(`/adminer/${account().username}/`)}
                target="_blank"
                rel="noopener"
              >
                Open database dashboard
                <ExternalLinkIcon class="btn-external-icon" />
              </a>
            }
          />
          <UserDatabasesPanel user={account()} />
        </div>
      )}
    </Show>
  );
}
