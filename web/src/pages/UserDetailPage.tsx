import { A, useNavigate, useParams } from "@solidjs/router";
import { Show, Switch, Match, createResource, createSignal, type JSX } from "solid-js";
import { ErrorBanner, PageHeader, TabBar } from "../components/ui/Feedback";
import {
  AccountIcon,
  ClockIcon,
  DatabaseIcon,
  ExternalLinkIcon,
  GlobeIcon,
  KeyIcon,
  SlidersIcon,
  TokenIcon,
} from "../components/ui/Icons";
import { api, apiErrorMessage } from "../lib/api";
import { currentUser } from "../lib/session";
import { useRole } from "../lib/role";
import type { User } from "../lib/types";
import { UserAccountPanel } from "../components/user/UserAccountPanel";
import { UserLimitsPanel } from "../components/user/UserLimitsPanel";
import { UserDomainsPanel } from "../components/user/UserDomainsPanel";
import { UserDatabasesPanel } from "../components/user/UserDatabasesPanel";
import { UserCronPanel } from "../components/user/UserCronPanel";
import { UserKeysPanel } from "../components/user/UserKeysPanel";
import { UserTokensPanel } from "../components/user/UserTokensPanel";

type TabId = "account" | "limits" | "domains" | "databases" | "cron" | "keys" | "tokens";

export function UserDetailPage() {
  const params = useParams();
  const navigate = useNavigate();
  const role = useRole();
  const id = () => {
    const raw = params.id ?? "";
    if (!/^[0-9]+$/.test(raw)) return null;
    const parsed = Number(raw);
    return Number.isSafeInteger(parsed) && parsed > 0 ? parsed : null;
  };
  return (
    <Show when={id()} fallback={<ErrorBanner message="Invalid user id." />}>
      {(userId) => (
        <UserDetailContent id={userId()} onDeleted={() => navigate(role.href("/users"))} />
      )}
    </Show>
  );
}

export function UserDetailContent(props: {
  id: number;
  onDeleted?: () => void;
}) {
  const role = useRole();
  const [user, userActions] = createResource(() => props.id, (id) =>
    api.get<User>(`/v1/users/${id}`),
  );
  const [tab, setTab] = createSignal<TabId>("account");
  const isSelf = () => currentUser()?.id === props.id;
  const root = () => role.role() === "root";

  const tabs = () => {
    const items: { id: TabId; label: string; icon: JSX.Element }[] = [
      { id: "account", label: "Account", icon: <AccountIcon /> },
      { id: "limits", label: "Limits & bandwidth", icon: <SlidersIcon /> },
      { id: "domains", label: "Domains", icon: <GlobeIcon /> },
      { id: "databases", label: "Databases", icon: <DatabaseIcon /> },
      { id: "cron", label: "Cronjobs", icon: <ClockIcon /> },
      { id: "keys", label: "SSH keys", icon: <KeyIcon /> },
    ];
    if (isSelf()) items.push({ id: "tokens", label: "API tokens", icon: <TokenIcon /> });
    return items;
  };

  async function reload(): Promise<void> {
    await userActions.refetch();
  }

  return (
    <div class="stack">
      <Show when={user.error}>
        <ErrorBanner message={apiErrorMessage(user.error)} />
      </Show>
      <Show when={user()} fallback={<div class="loading">Loading account…</div>}>
        {(account) => (
          <>
            <PageHeader
              title={account().display_name || account().username}
              subtitle={`Account #${account().id} · @${account().username} · ${account().role}`}
              actions={
                <div class="page-actions">
                  <Show when={root()}>
                    <A href={role.href("/users")} class="btn btn-secondary btn-sm">Back to users</A>
                  </Show>
                  <a
                    class="btn btn-secondary btn-sm btn-external"
                    href={`/files/${account().username}/`}
                    target="_blank"
                    rel="noopener"
                  >
                    Files
                    <ExternalLinkIcon class="btn-external-icon" />
                  </a>
                  <a
                    class="btn btn-secondary btn-sm btn-external"
                    href={`/adminer/${account().username}/`}
                    target="_blank"
                    rel="noopener"
                  >
                    Adminer
                    <ExternalLinkIcon class="btn-external-icon" />
                  </a>
                </div>
              }
            />
            <TabBar tabs={tabs()} active={tab()} onSelect={setTab} />
            <Switch>
              <Match when={tab() === "account"}>
                <UserAccountPanel
                  user={account()}
                  admin={root()}
                  onChanged={reload}
                  onDeleted={props.onDeleted}
                />
              </Match>
              <Match when={tab() === "limits"}>
                <UserLimitsPanel user={account()} admin={root()} onChanged={reload} />
              </Match>
              <Match when={tab() === "domains"}>
                <UserDomainsPanel user={account()} />
              </Match>
              <Match when={tab() === "databases"}>
                <UserDatabasesPanel user={account()} />
              </Match>
              <Match when={tab() === "cron"}>
                <UserCronPanel user={account()} />
              </Match>
              <Match when={tab() === "keys"}>
                <UserKeysPanel user={account()} />
              </Match>
              <Match when={tab() === "tokens" && isSelf()}>
                <UserTokensPanel />
              </Match>
            </Switch>
          </>
        )}
      </Show>
    </div>
  );
}
