import { Route, Router } from "@solidjs/router";
import { Show, onMount, type ParentProps } from "solid-js";
import { bootstrap, ready, session } from "./lib/session";
import { AppShell } from "./components/AppShell";
import { LoginPage } from "./pages/LoginPage";
import { HomePage } from "./pages/HomePage";
import { UsersPage } from "./pages/UsersPage";
import { UserDetailPage } from "./pages/UserDetailPage";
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
