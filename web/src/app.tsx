import { Route, Router } from "@solidjs/router";
import { Show, onMount, type ParentProps } from "solid-js";
import { bootstrap, ready, session } from "./lib/session";
import { AppShell } from "./components/AppShell";
import { LoginPage } from "./pages/LoginPage";
import { HomePage } from "./pages/HomePage";
import { UsersPage } from "./pages/UsersPage";
import { UserDetailPage } from "./pages/UserDetailPage";
import { AccountPage } from "./pages/AccountPage";
import { DatabasesPage } from "./pages/DatabasesPage";
import { DomainsPage } from "./pages/DomainsPage";
import { CronjobsPage } from "./pages/CronjobsPage";
import { SecurityPage } from "./pages/SecurityPage";
import { FilesPage } from "./pages/FilesPage";
import { PackagesPage } from "./pages/PackagesPage";
import { JobsPage } from "./pages/JobsPage";
import { AuditPage } from "./pages/AuditPage";
import { MetricsPage } from "./pages/MetricsPage";
import { NotFoundPage } from "./pages/NotFoundPage";

function Root(props: ParentProps) {
  onMount(() => {
    void bootstrap();
  });
  return (
    <Show when={ready()} fallback={<div class="boot-screen">Loading r3panel…</div>}>
      <Show when={session()} fallback={<LoginPage />}>
        <AppShell>{props.children}</AppShell>
      </Show>
    </Show>
  );
}

export function App() {
  return (
    <Router root={Root}>
      <Route path="/" component={HomePage} />
      <Route path="/files" component={FilesPage} />
      <Route path="/account" component={AccountPage} />
      <Route path="/databases" component={DatabasesPage} />
      <Route path="/domains" component={DomainsPage} />
      <Route path="/cronjobs" component={CronjobsPage} />
      <Route path="/security" component={SecurityPage} />
      <Route path="/users" component={UsersPage} />
      <Route path="/users/:id" component={UserDetailPage} />
      <Route path="/packages" component={PackagesPage} />
      <Route path="/jobs" component={JobsPage} />
      <Route path="/audit" component={AuditPage} />
      <Route path="/metrics" component={MetricsPage} />
      <Route path="*" component={NotFoundPage} />
    </Router>
  );
}
