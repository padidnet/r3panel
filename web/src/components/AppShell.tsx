import { A } from "@solidjs/router";
import { For, type ParentProps } from "solid-js";
import { useRole } from "../lib/role";
import { AppHeader, type NavItem } from "./AppHeader";
import { ToastHost } from "./ui/Toast";

function userNav(href: (suffix: string) => string): NavItem[] {
  return [
    { href: href("/files"), label: "Files" },
    { href: href("/databases"), label: "Databases" },
    { href: href("/domains"), label: "Domains" },
    { href: href("/cronjobs"), label: "Cronjobs" },
    { href: href("/security"), label: "Security" },
    { href: href("/account"), label: "Account" },
  ];
}

function rootNav(href: (suffix: string) => string): NavItem[] {
  return [
    { href: href("/dashboard"), label: "Dashboard" },
    { href: href("/users"), label: "Users" },
    { href: href("/packages"), label: "Packages" },
    { href: href("/jobs"), label: "Jobs" },
    { href: href("/audit"), label: "Audit" },
    { href: href("/metrics"), label: "Metrics" },
  ];
}

export function AppShell(props: ParentProps) {
  const role = useRole();
  const nav = () => (role.role() === "root" ? rootNav(role.href) : userNav(role.href));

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
