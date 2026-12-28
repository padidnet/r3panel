import { useLocation, useNavigate, useParams } from "@solidjs/router";
import {
  Show,
  createEffect,
  createMemo,
  createRenderEffect,
  onCleanup,
  type ParentProps,
} from "solid-js";
import { applyRoleBranding } from "../lib/branding";
import { RoleContext, roleBase, type PanelRole } from "../lib/role";
import { currentUser } from "../lib/session";
import { AppShell } from "./AppShell";

let activeRoleOwner: symbol | null = null;

export function RoleLayout(props: ParentProps & { role: PanelRole }) {
  const params = useParams();
  const location = useLocation();
  const navigate = useNavigate();
  const user = () => currentUser();
  const username = () => params.username ?? "";

  const valid = createMemo(() => {
    const account = user();
    if (!account || username() !== account.username) return false;
    return props.role === "user" || account.role === "root";
  });

  const suffix = () => {
    const base = import.meta.env.BASE_URL.replace(/\/$/, "");
    let pathname = location.pathname;
    if (base && pathname.startsWith(base)) pathname = pathname.slice(base.length) || "/";
    const parts = pathname.split("/").filter(Boolean);
    const rest = parts.slice(2);
    return rest.length ? `/${rest.join("/")}` : "";
  };

  function redirectTarget(): string {
    const account = user();
    if (!account) return "/";
    if (props.role === "root" && account.role !== "root") {
      return `${roleBase("user", account.username)}/account`;
    }
    if (username() !== account.username) {
      return `${roleBase(props.role, account.username)}${suffix() || (props.role === "root" ? "/dashboard" : "/account")}`;
    }
    return props.role === "root"
      ? `${roleBase("root", account.username)}/dashboard`
      : `${roleBase("user", account.username)}/account`;
  }

  createEffect(() => {
    if (!valid()) navigate(redirectTarget(), { replace: true });
  });

  const roleOwner = Symbol("r3panel-role");
  createRenderEffect(() => {
    activeRoleOwner = roleOwner;
    applyRoleBranding(props.role);
  });
  onCleanup(() => {
    if (activeRoleOwner !== roleOwner) return;
    activeRoleOwner = null;
    applyRoleBranding(null);
  });

  const value = {
    role: () => props.role,
    username,
    prefix: () => roleBase(props.role, username()),
    href: (suffixPath: string) =>
      `${roleBase(props.role, username())}${suffixPath.startsWith("/") ? suffixPath : `/${suffixPath}`}`,
  };

  return (
    <Show when={valid()} fallback={<div class="boot-screen">Redirecting…</div>}>
      <RoleContext.Provider value={value}>
        <AppShell>{props.children}</AppShell>
      </RoleContext.Provider>
    </Show>
  );
}
