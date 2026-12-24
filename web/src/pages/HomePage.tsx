import { Navigate } from "@solidjs/router";
import { Show } from "solid-js";
import { isRoot } from "../lib/session";
import { DashboardPage } from "./DashboardPage";

export function HomePage() {
  return (
    <Show when={isRoot()} fallback={<Navigate href="/account" />}>
      <DashboardPage />
    </Show>
  );
}
