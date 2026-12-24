import { A, useNavigate } from "@solidjs/router";
import { For, Show, type ParentProps } from "solid-js";
import { currentUser, isRoot, logout } from "../lib/session";
import { Logo } from "./Logo";
import { Badge } from "./ui/Feedback";
import { Button } from "./ui/Button";
import { ExternalLinkIcon } from "./ui/Icons";
import { ToastHost, toast } from "./ui/Toast";

interface NavItem {
  href: string;
  label: string;
  end?: boolean;
  external?: boolean;
}

const userNav = (username: string): NavItem[] => [
  { href: `/files/${username}/`, label: "Files", external: true },
  { href: "/databases", label: "Databases" },
  { href: "/domains", label: "Domains" },
  { href: "/cronjobs", label: "Cronjobs" },
  { href: "/security", label: "Security" },
  { href: "/account", label: "Account" },
];

const adminNav: NavItem[] = [
  { href: "/", label: "Dashboard", end: true },
  { href: "/users", label: "Users" },
  { href: "/packages", label: "Packages" },
  { href: "/jobs", label: "Jobs" },
  { href: "/audit", label: "Audit" },
  { href: "/metrics", label: "Metrics" },
];

export function AppShell(props: ParentProps) {
  const navigate = useNavigate();
  const user = () => currentUser();
  const nav = () => {
    const account = user();
    if (!account) return [];
    return isRoot() ? [...userNav(account.username), ...adminNav] : userNav(account.username);
  };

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
          <span class="brand-logo">
            <Logo />
          </span>
          <div>
            <strong>r3panel</strong>
            <span class="brand-subtitle">rock-solid hosting</span>
          </div>
        </div>
        <nav class="nav" aria-label="Primary">
          <For each={nav()}>
            {(item) => (
              <Show
                when={item.external}
                fallback={
                  <A href={item.href} end={item.end} class="nav-link" activeClass="nav-link-active">
                    {item.label}
                  </A>
                }
              >
                <a class="nav-link nav-link-external" href={item.href} target="_blank" rel="noopener">
                  <span>{item.label}</span>
                  <ExternalLinkIcon class="nav-external-icon" />
                </a>
              </Show>
            )}
          </For>
        </nav>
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
