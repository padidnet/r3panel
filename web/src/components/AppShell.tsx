import { A } from "@solidjs/router";
import { For, type ParentProps } from "solid-js";
import { useRole } from "../lib/role";
import { AppHeader, type NavItem } from "./AppHeader";
import {
  AccountIcon,
  AuditIcon,
  ClockIcon,
  DashboardIcon,
  DatabaseIcon,
  FilesIcon,
  GlobeIcon,
  JobsIcon,
  MetricsIcon,
  PackageIcon,
  ShieldIcon,
  UsersIcon,
} from "./ui/Icons";
import { ToastHost } from "./ui/Toast";

function userNav(href: (suffix: string) => string): NavItem[] {
  return [
    { href: href("/files"), label: "Files", icon: <FilesIcon /> },
    { href: href("/databases"), label: "Databases", icon: <DatabaseIcon /> },
    { href: href("/domains"), label: "Domains", icon: <GlobeIcon /> },
    { href: href("/cronjobs"), label: "Cronjobs", icon: <ClockIcon /> },
    { href: href("/security"), label: "Security", icon: <ShieldIcon /> },
    { href: href("/account"), label: "Account", icon: <AccountIcon /> },
  ];
}

function rootNav(href: (suffix: string) => string): NavItem[] {
  return [
    { href: href("/dashboard"), label: "Dashboard", icon: <DashboardIcon /> },
    { href: href("/users"), label: "Users", icon: <UsersIcon /> },
    { href: href("/packages"), label: "Packages", icon: <PackageIcon /> },
    { href: href("/jobs"), label: "Jobs", icon: <JobsIcon /> },
    { href: href("/audit"), label: "Audit", icon: <AuditIcon /> },
    { href: href("/metrics"), label: "Metrics", icon: <MetricsIcon /> },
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
              {item.icon}
              {item.label}
            </A>
          )}
        </For>
      </nav>
      <ToastHost />
    </div>
  );
}
