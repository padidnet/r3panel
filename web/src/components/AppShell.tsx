import { A, useNavigate } from "@solidjs/router";
import { For, Show, type ParentProps } from "solid-js";
import { currentUser, isRoot, logout } from "../lib/session";
import { Badge } from "./ui/Feedback";
import { Button } from "./ui/Button";
import { ToastHost, toast } from "./ui/Toast";

interface NavItem {
  href: string;
  label: string;
  end?: boolean;
}

const rootNav: NavItem[] = [
  { href: "/", label: "Dashboard", end: true },
  { href: "/users", label: "Users" },
  { href: "/packages", label: "Packages" },
  { href: "/jobs", label: "Jobs" },
  { href: "/audit", label: "Audit" },
  { href: "/metrics", label: "Metrics" },
];

const accountNav: NavItem[] = [{ href: "/", label: "My account", end: true }];

export function AppShell(props: ParentProps) {
  const navigate = useNavigate();
  const user = () => currentUser();
  const nav = () => (isRoot() ? rootNav : accountNav);

  async function signOut(): Promise<void> {
    try {
      await logout();
      navigate("/", { replace: true });
    } catch {
      toast.error("Could not log out");
    }
  }

  return (
    <div class="shell">
      <aside class="sidebar">
        <div class="brand">
          <span class="brand-mark" aria-hidden="true">r3</span>
          <div>
            <strong>r3panel</strong>
            <span>rock-solid hosting</span>
          </div>
        </div>
        <nav class="nav" aria-label="Primary">
          <For each={nav()}>
            {(item) => (
              <A href={item.href} end={item.end} class="nav-link" activeClass="nav-link-active">
                {item.label}
              </A>
            )}
          </For>
        </nav>
        <Show when={user()}>
          {(account) => (
            <div class="sidebar-links">
              <span class="sidebar-heading">Shortcuts</span>
              <a class="nav-link" href={`/files/${account().username}/`} target="_blank" rel="noopener">
                Files (Dufs)
              </a>
              <a class="nav-link" href={`/adminer/${account().username}/`} target="_blank" rel="noopener">
                Database (Adminer)
              </a>
            </div>
          )}
        </Show>
        <div class="sidebar-footer">
          <span>No network listener</span>
          <span>Unix socket API</span>
        </div>
      </aside>
      <div class="main">
        <header class="topbar">
          <div class="topbar-context">
            <Show when={user()}>
              {(account) => (
                <>
                  <span class="topbar-name">
                    {account().display_name || account().username}
                  </span>
                  <span class="topbar-username">@{account().username}</span>
                  <Badge tone={account().role === "root" ? "info" : "neutral"}>
                    {account().role}
                  </Badge>
                  <Show when={account().disabled}>
                    <Badge tone="danger">disabled</Badge>
                  </Show>
                </>
              )}
            </Show>
          </div>
          <Button type="button" variant="ghost" size="sm" onClick={() => void signOut()}>
            Log out
          </Button>
        </header>
        <main class="content">{props.children}</main>
      </div>
      <ToastHost />
    </div>
  );
}
