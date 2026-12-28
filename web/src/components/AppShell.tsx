import { A } from "@solidjs/router";
import { For, createResource, type ParentProps } from "solid-js";
import { useRole } from "../lib/role";
import { api } from "../lib/api";
import { currentUser } from "../lib/session";
import type { UserLimits } from "../lib/types";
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
  MonitorIcon,
  PackageIcon,
  ShieldIcon,
  UsersIcon,
} from "./ui/Icons";
import { ToastHost } from "./ui/Toast";

function userNav(href: (suffix: string) => string, limits: UserLimits | null | undefined): NavItem[] {
  const items: NavItem[] = [];
  if (limits?.effective.webdav_enabled) {
    items.push({ href: href("/files"), label: "Files", icon: <FilesIcon /> });
  }
  if (limits?.effective.max_databases !== 0) {
    items.push({ href: href("/databases"), label: "Databases", icon: <DatabaseIcon /> });
  }
  if (limits?.effective.max_domains !== 0) {
    items.push({ href: href("/domains"), label: "Domains", icon: <GlobeIcon /> });
  }
  if ((limits?.effective.max_apps ?? 0) > 0) {
    items.push({ href: href("/apps"), label: "Apps", icon: <MonitorIcon /> });
  }
  if (limits?.effective.cron_enabled) {
    items.push({ href: href("/cronjobs"), label: "Cronjobs", icon: <ClockIcon /> });
  }
  items.push({ href: href("/security"), label: "Security", icon: <ShieldIcon /> });
  items.push({ href: href("/account"), label: "Account", icon: <AccountIcon /> });
  return items;
}

function rootNav(href: (suffix: string) => string): NavItem[] {
  return [
    { href: href("/dashboard"), label: "Dashboard", icon: <DashboardIcon /> },
    { href: href("/users"), label: "Users", icon: <UsersIcon /> },
    { href: href("/packages"), label: "Packages", icon: <PackageIcon /> },
    { href: href("/jobs"), label: "Jobs", icon: <JobsIcon /> },
    { href: href("/audit"), label: "Audit", icon: <AuditIcon /> },
    { href: href("/metrics"), label: "Metrics", icon: <MetricsIcon /> },
    { href: href("/security"), label: "Security", icon: <ShieldIcon /> },
  ];
}

export function AppShell(props: ParentProps) {
  const role = useRole();
  const [limits] = createResource(
    () => (role.role() === "user" ? currentUser()?.id : undefined),
    (id) => (id ? api.get<UserLimits>(`/v1/users/${id}/limits`) : Promise.resolve(undefined)),
  );
  const nav = () => (role.role() === "root" ? rootNav(role.href) : userNav(role.href, limits()));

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
