import { Navigate, Route, Router, useLocation } from "@solidjs/router";
import { Show, onMount, type ParentProps } from "solid-js";
import { bootstrap, ready, session } from "./lib/session";
import { useRole, type PanelRole } from "./lib/role";
import { roleBase } from "./lib/role";
import { currentUser } from "./lib/session";
import { BASE_PATH, stripBase } from "./lib/base";
import { RoleLayout } from "./components/RoleLayout";
import { LoginPage } from "./pages/LoginPage";
import { UsersPage } from "./pages/UsersPage";
import { UserDetailPage } from "./pages/UserDetailPage";
import { AccountPage } from "./pages/AccountPage";
import { DatabasesPage } from "./pages/DatabasesPage";
import { DomainsPage } from "./pages/DomainsPage";
import { AppsPage } from "./pages/AppsPage";
import { CronjobsPage } from "./pages/CronjobsPage";
import { SecurityPage } from "./pages/SecurityPage";
import { FilesPage } from "./pages/FilesPage";
import { PackagesPage } from "./pages/PackagesPage";
import { JobsPage } from "./pages/JobsPage";
import { AuditPage } from "./pages/AuditPage";
import { MetricsPage } from "./pages/MetricsPage";
import { DashboardPage } from "./pages/DashboardPage";
import { NotFoundPage } from "./pages/NotFoundPage";

function Root(props: ParentProps) {
  const location = useLocation();
  const addingAccount = () => stripBase(location.pathname) === "/add-account";
  onMount(() => {
    void bootstrap();
  });
  return (
    <Show when={ready()} fallback={<div class="boot-screen">Loading r3panel…</div>}>
      <Show
        when={!addingAccount() && session()}
        fallback={<LoginPage addAccount={addingAccount()} />}
      >
        {props.children}
      </Show>
    </Show>
  );
}

function AddAccountRoute() {
  return null;
}

function HomeRedirect() {
  const user = () => currentUser();
  const target = () => {
    const account = user();
    if (!account) return "/";
    return account.role === "root"
      ? `${roleBase("root", account.username)}/dashboard`
      : `${roleBase("user", account.username)}/account`;
  };
  return <Navigate href={target()} />;
}

function RoleLanding() {
  const role = useRole();
  return (
    <Navigate href={role.role() === "root" ? role.href("/dashboard") : role.href("/account")} />
  );
}

function RootRoleLayout(props: ParentProps) {
  return <RoleLayout role="root">{props.children}</RoleLayout>;
}

function UserRoleLayout(props: ParentProps) {
  return <RoleLayout role="user">{props.children}</RoleLayout>;
}

function LegacyRedirect(props: { role: PanelRole; suffix: string }) {
  const location = useLocation();
  const user = () => currentUser();
  const href = () => {
    const account = user();
    if (!account) return "/";
    const role = props.role === "root" && account.role !== "root" ? "user" : props.role;
    const fallback = role === "root" ? "/dashboard" : "/account";
    return `${roleBase(role, account.username)}${props.suffix || fallback}${location.search}`;
  };
  return <Navigate href={href()} />;
}

export function App() {
  return (
    <Router base={BASE_PATH || undefined} root={Root}>
      <Route path="/" component={HomeRedirect} />
      <Route path="/add-account" component={AddAccountRoute} />
      <Route path="/root/:username" component={RootRoleLayout}>
        <Route path="/" component={RoleLanding} />
        <Route path="/dashboard" component={DashboardPage} />
        <Route path="/users" component={UsersPage} />
        <Route path="/users/:id" component={UserDetailPage} />
        <Route path="/packages" component={PackagesPage} />
        <Route path="/jobs" component={JobsPage} />
        <Route path="/audit" component={AuditPage} />
        <Route path="/metrics" component={MetricsPage} />
        <Route path="/security" component={SecurityPage} />
      </Route>
      <Route path="/user/:username" component={UserRoleLayout}>
        <Route path="/" component={RoleLanding} />
        <Route path="/files" component={FilesPage} />
        <Route path="/account" component={AccountPage} />
        <Route path="/databases" component={DatabasesPage} />
        <Route path="/domains" component={DomainsPage} />
        <Route path="/apps" component={AppsPage} />
        <Route path="/cronjobs" component={CronjobsPage} />
        <Route path="/security" component={SecurityPage} />
      </Route>
      <Route path="/files" component={() => <LegacyRedirect role="user" suffix="/files" />} />
      <Route path="/account" component={() => <LegacyRedirect role="user" suffix="/account" />} />
      <Route path="/databases" component={() => <LegacyRedirect role="user" suffix="/databases" />} />
      <Route path="/domains" component={() => <LegacyRedirect role="user" suffix="/domains" />} />
      <Route path="/apps" component={() => <LegacyRedirect role="user" suffix="/apps" />} />
      <Route path="/cronjobs" component={() => <LegacyRedirect role="user" suffix="/cronjobs" />} />
      <Route path="/security" component={() => <LegacyRedirect role="user" suffix="/security" />} />
      <Route path="/users" component={() => <LegacyRedirect role="root" suffix="/users" />} />
      <Route path="/packages" component={() => <LegacyRedirect role="root" suffix="/packages" />} />
      <Route path="/jobs" component={() => <LegacyRedirect role="root" suffix="/jobs" />} />
      <Route path="/audit" component={() => <LegacyRedirect role="root" suffix="/audit" />} />
      <Route path="/metrics" component={() => <LegacyRedirect role="root" suffix="/metrics" />} />
      <Route path="/users/:id" component={() => <LegacyRedirect role="root" suffix={useLocation().pathname} />} />
      <Route path="*" component={NotFoundPage} />
    </Router>
  );
}
