import { A } from "@solidjs/router";
import { For, type ParentProps } from "solid-js";
import { isRoot } from "../lib/session";
import { AppHeader, type NavItem } from "./AppHeader";
import { ToastHost } from "./ui/Toast";

const userNav: NavItem[] = [
  { href: "/files", label: "Files" },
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
  const nav = () => (isRoot() ? [...userNav, ...adminNav] : userNav);

  return (
    <div class="shell">
      <AppHeader items={nav()} />
      <main class="content">{props.children}</main>
      <nav class="mobile-nav" aria-label="Primary mobile">
        <For each={nav()}>
          {(item) => (
            <A
              href={item.href}
              end={item.end}
              class="mobile-nav-link"
              activeClass="nav-link-active"
            >
              {item.label}
            </A>
          )}
        </For>
      </nav>
      <ToastHost />
    </div>
  );
}
