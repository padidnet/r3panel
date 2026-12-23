import { Show } from "solid-js";
import { currentUser } from "../lib/session";
import { DashboardPage } from "./DashboardPage";
import { UserDetailContent } from "./UserDetailPage";

export function HomePage() {
  const user = () => currentUser();
  return (
    <Show when={user()} fallback={null}>
      {(account) => (
        <Show
          when={account().role === "root"}
          fallback={<UserDetailContent id={account().id} embedded />}
        >
          <DashboardPage />
        </Show>
      )}
    </Show>
  );
}
