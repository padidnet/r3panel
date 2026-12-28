import { A, useLocation, useNavigate } from "@solidjs/router";
import {
  For,
  Show,
  createEffect,
  createMemo,
  createSignal,
  on,
  onCleanup,
  onMount,
  type JSX,
} from "solid-js";
import { savedAccounts, type SavedAccount } from "../lib/accounts";
import { api } from "../lib/api";
import { branding } from "../lib/branding";
import { currentUser, logout, refreshMe } from "../lib/session";
import { roleBase, useRole, type PanelRole } from "../lib/role";
import { stripBase, withBase } from "../lib/base";
import { setTheme, theme, type ThemePreference } from "../lib/theme";
import { Avatar } from "./Avatar";
import { NotificationBell } from "./NotificationBell";
import { Logo } from "./Logo";
import { Badge } from "./ui/Feedback";
import { FormModal, type FieldSpec } from "./ui/FormModal";
import {
  AccountIcon,
  ExternalLinkIcon,
  KeyIcon,
  LogoutIcon,
  MonitorIcon,
  MoonIcon,
  SunIcon,
  UserPlusIcon,
} from "./ui/Icons";
import { toast } from "./ui/Toast";

export interface NavItem {
  href: string;
  label: string;
  icon?: JSX.Element;
  end?: boolean;
}

const selfPasswordFields: FieldSpec[] = [
  { name: "current_password", label: "Current password", type: "password", required: true },
  { name: "new_password", label: "New password", type: "password", required: true },
];

const themeOptions: { value: ThemePreference; label: string }[] = [
  { value: "system", label: "System" },
  { value: "light", label: "Light" },
  { value: "dark", label: "Dark" },
];

function isNavActive(item: NavItem, pathname: string): boolean {
  const path = stripBase(pathname);
  if (item.end) return path === item.href;
  return path === item.href || path.startsWith(`${item.href}/`);
}

function AccountSwitchCard(props: {
  account: SavedAccount;
  role: PanelRole;
  currentRole: PanelRole;
  currentUsername: string;
}) {
  const href = () =>
    withBase(
      props.role === "root"
        ? `${roleBase("root", props.account.username)}/dashboard`
        : `${roleBase("user", props.account.username)}/account`,
    );
  const active = () =>
    props.currentRole === props.role && props.currentUsername === props.account.username;
  const roleLabel = () => (props.role === "root" ? "Root" : "User");
  const displayName = () => props.account.display_name || props.account.username;
  return (
    <a
      class={`account-switch-card account-switch-card-${props.role}${active() ? " active" : ""}`}
      href={href()}
      target="_blank"
      rel="noopener"
      title={`Open ${displayName()} (${roleLabel()}) in a new tab`}
      role="menuitem"
    >
      <span class={`account-switch-avatar account-switch-avatar-${props.role}`}>
        <Avatar email={props.account.email} name={displayName()} />
      </span>
      <span class="account-switch-copy">
        <strong>{displayName()}</strong>
        <span>@{props.account.username}</span>
      </span>
      <span class="account-switch-side">
        <span class={`account-role-badge account-role-badge-${props.role}`}>
          {roleLabel()}
        </span>
        <ExternalLinkIcon class="account-switch-open" />
      </span>
    </a>
  );
}

function UserMenu(props: {
  open: boolean;
  onToggle: () => void;
  onClose: () => void;
}) {
  const navigate = useNavigate();
  const role = useRole();
  const [passwordOpen, setPasswordOpen] = createSignal(false);
  const user = () => currentUser();
  const displayName = () => {
    const account = user();
    return account ? account.display_name || account.username : "";
  };
  const username = () => user()?.username ?? "";

  async function signOut(): Promise<void> {
    props.onClose();
    try {
      await logout();
      navigate("/", { replace: true });
    } catch {
      toast.error("Could not log out");
    }
  }

  function openPassword(): void {
    props.onClose();
    setPasswordOpen(true);
  }

  async function savePassword(values: Record<string, unknown>): Promise<void> {
    await api.post("/v1/auth/password", {
      current_password: values.current_password,
      new_password: values.new_password,
    });
    toast.success("Password changed; other sessions were revoked");
    await refreshMe().catch(() => undefined);
  }

  return (
    <>
      <div class="user-menu">
        <button
          type="button"
          class="user-menu-trigger"
          aria-haspopup="menu"
          aria-expanded={props.open}
          onClick={props.onToggle}
        >
          <Avatar email={user()?.email} name={displayName()} />
          <span class="user-menu-copy">
            <span class="user-menu-name">{displayName()}</span>
            <span class="user-menu-username">@{username()}</span>
          </span>
          <svg class="user-menu-chevron" viewBox="0 0 16 16" fill="none" aria-hidden="true">
            <path
              d="m3.5 6 4.5 4.5L12.5 6"
              stroke="currentColor"
              stroke-width="1.7"
              stroke-linecap="round"
              stroke-linejoin="round"
            />
          </svg>
        </button>
        <Show when={props.open}>
          <div class="header-menu user-menu-panel" role="menu" aria-label="Account menu">
            <div class="user-menu-details">
              <span class={`account-switch-avatar account-switch-avatar-${role.role()}`}>
                <Avatar email={user()?.email} name={displayName()} size="lg" />
              </span>
              <div class="user-menu-details-copy">
                <strong>{displayName()}</strong>
                <span class="user-menu-details-username">@{username()}</span>
                <Show when={user()?.email}>
                  <span class="user-menu-details-email">{user()?.email}</span>
                </Show>
                <div class="user-menu-badges">
                  <Badge tone={user()?.role === "root" ? "info" : "neutral"}>
                    {user()?.role ?? "user"}
                  </Badge>
                  <Show when={user()?.disabled}>
                    <Badge tone="danger">disabled</Badge>
                  </Show>
                </div>
              </div>
            </div>
            <div class="user-menu-divider" aria-hidden="true" />
            <div class="user-menu-accounts" role="group" aria-label="Saved accounts">
              <span class="user-menu-role-label">Accounts</span>
              <For each={savedAccounts()}>
                {(account) => (
                  <Show
                    when={account.role === "root"}
                    fallback={
                      <AccountSwitchCard
                        account={account}
                        role="user"
                        currentRole={role.role()}
                        currentUsername={username()}
                      />
                    }
                  >
                    <AccountSwitchCard
                      account={account}
                      role="root"
                      currentRole={role.role()}
                      currentUsername={username()}
                    />
                    <AccountSwitchCard
                      account={account}
                      role="user"
                      currentRole={role.role()}
                      currentUsername={username()}
                    />
                  </Show>
                )}
              </For>
              <a
                class="menu-item account-add-item"
                href={withBase("/add-account")}
                target="_blank"
                rel="noopener"
                role="menuitem"
                onClick={props.onClose}
              >
                <span class="menu-item-label">
                  <UserPlusIcon />
                  Add account
                </span>
                <ExternalLinkIcon class="menu-item-trailing" />
              </a>
            </div>
            <div class="user-menu-divider" aria-hidden="true" />
            <Show when={role.role() === "user"}>
              <A href={role.href("/account")} class="menu-item" role="menuitem" onClick={props.onClose}>
                <span class="menu-item-label">
                  <AccountIcon />
                  Account settings
                </span>
              </A>
            </Show>
            <button type="button" class="menu-item" role="menuitem" onClick={openPassword}>
              <span class="menu-item-label">
                <KeyIcon />
                Change password
              </span>
            </button>
            <div class="user-menu-divider" aria-hidden="true" />
            <div class="user-menu-theme">
              <span class="user-menu-theme-label">Theme</span>
              <div class="theme-switcher" role="group" aria-label="Theme">
                <For each={themeOptions}>
                  {(option) => (
                    <button
                      type="button"
                      class={`theme-option${theme() === option.value ? " theme-option-active" : ""}`}
                      aria-pressed={theme() === option.value}
                      onClick={() => setTheme(option.value)}
                    >
                      {option.value === "system" ? (
                        <MonitorIcon class="theme-option-icon" />
                      ) : option.value === "light" ? (
                        <SunIcon class="theme-option-icon" />
                      ) : (
                        <MoonIcon class="theme-option-icon" />
                      )}
                      <span>{option.label}</span>
                    </button>
                  )}
                </For>
              </div>
            </div>
            <div class="user-menu-divider" aria-hidden="true" />
            <button
              type="button"
              class="menu-item menu-item-danger"
              role="menuitem"
              onClick={() => void signOut()}
            >
              <span class="menu-item-label">
                <LogoutIcon />
                Log out
              </span>
            </button>
          </div>
        </Show>
      </div>
      <FormModal
        open={passwordOpen()}
        title="Change password"
        description="Requires the current password; other sessions are revoked."
        fields={selfPasswordFields}
        onSubmit={savePassword}
        onClose={() => setPasswordOpen(false)}
      />
    </>
  );
}

export function AppHeader(props: { items: NavItem[] }) {
  const role = useRole();
  const location = useLocation();
  const brand = branding;
  const [openMenu, setOpenMenu] = createSignal<"more" | "user" | null>(null);
  const [visibleCount, setVisibleCount] = createSignal(props.items.length);
  let headerRef: HTMLElement | undefined;
  let navRef: HTMLDivElement | undefined;
  let measureRef: HTMLDivElement | undefined;
  let resizeObserver: ResizeObserver | null = null;

  const visibleItems = createMemo(() => props.items.slice(0, visibleCount()));
  const hiddenItems = createMemo(() => props.items.slice(visibleCount()));
  const moreActive = createMemo(() =>
    hiddenItems().some((item) => isNavActive(item, location.pathname)),
  );

  function recalculateNav(): void {
    if (!navRef || !measureRef) return;
    const items = props.items;
    const total = items.length;
    const available = navRef.clientWidth;
    if (total === 0 || available <= 0) {
      setVisibleCount(total);
      return;
    }
    const measureItems = Array.from(
      measureRef.querySelectorAll<HTMLElement>("[data-measure-nav]"),
    );
    const widths = measureItems.map((node) => node.getBoundingClientRect().width);
    const moreMeasure = measureRef.querySelector<HTMLElement>("[data-measure-more]");
    const style = getComputedStyle(measureRef);
    const gap = Number.parseFloat(style.columnGap || style.gap || "0") || 0;
    const moreWidth = moreMeasure?.getBoundingClientRect().width ?? 0;
    const totalWidth =
      widths.reduce((sum, width) => sum + width, 0) + gap * Math.max(0, total - 1);
    if (totalWidth <= available) {
      setVisibleCount(total);
      return;
    }
    let used = 0;
    let count = 0;
    for (let index = 0; index < total; index += 1) {
      const nextUsed = used + (count > 0 ? gap : 0) + (widths[index] ?? 0);
      if (nextUsed + gap + moreWidth <= available) {
        used = nextUsed;
        count += 1;
      } else {
        break;
      }
    }
    let visible = count;
    if (total - visible === 1) {
      visible = visible > 0 ? visible - 1 : total;
    }
    if (total - visible < 2) visible = total;
    setVisibleCount(visible);
  }

  function toggleMore(): void {
    setOpenMenu((current) => (current === "more" ? null : "more"));
  }

  function toggleUser(): void {
    setOpenMenu((current) => (current === "user" ? null : "user"));
  }

  function closeMenus(): void {
    setOpenMenu(null);
  }

  function onDocumentPointerDown(event: PointerEvent): void {
    if (!headerRef || !(event.target instanceof Node) || !headerRef.contains(event.target)) {
      closeMenus();
    }
  }

  function onDocumentKeyDown(event: KeyboardEvent): void {
    if (event.key === "Escape") closeMenus();
  }

  createEffect(
    on(
      () => props.items.map((item) => `${item.href}:${item.label}`).join("|"),
      () => {
        setVisibleCount(props.items.length);
        recalculateNav();
      },
    ),
  );

  createEffect(
    on(
      () => location.pathname,
      () => closeMenus(),
    ),
  );

  onMount(() => {
    recalculateNav();
    resizeObserver =
      typeof ResizeObserver === "undefined"
        ? null
        : new ResizeObserver(() => recalculateNav());
    if (resizeObserver && navRef) resizeObserver.observe(navRef);
    window.addEventListener("resize", recalculateNav);
    document.addEventListener("pointerdown", onDocumentPointerDown);
    document.addEventListener("keydown", onDocumentKeyDown);
    if (document.fonts?.ready) {
      void document.fonts.ready.then(() => recalculateNav()).catch(() => undefined);
    }
  });

  onCleanup(() => {
    resizeObserver?.disconnect();
    window.removeEventListener("resize", recalculateNav);
    document.removeEventListener("pointerdown", onDocumentPointerDown);
    document.removeEventListener("keydown", onDocumentKeyDown);
  });

  return (
    <header class="app-header" ref={headerRef}>
      <div class="app-header-inner">
        <A
          href={role.role() === "root" ? role.href("/dashboard") : role.href("/account")}
          class="header-brand"
          aria-label={`${brand().title} home`}
        >
          <span class="brand-mark">
            <Logo class="brand-logo" role={role.role()} />
          </span>
          <span class="brand-copy">
            <strong class="brand-title">{brand().title}</strong>
            <Show when={brand().description}>
              <span class="brand-description">{brand().description}</span>
            </Show>
          </span>
        </A>

        <div class="header-nav-wrap" ref={navRef}>
          <nav class="header-nav" aria-label="Primary">
            <For each={visibleItems()}>
              {(item) => (
                <A
                  href={item.href}
                  end={item.end}
                  class="nav-link"
                  activeClass="nav-link-active"
                  onClick={closeMenus}
                >
                  {item.icon}
                  {item.label}
                </A>
              )}
            </For>
            <Show when={hiddenItems().length > 0}>
              <div class="nav-more">
                <button
                  type="button"
                  class={`nav-link nav-more-button${moreActive() ? " nav-link-active" : ""}`}
                  aria-haspopup="menu"
                  aria-expanded={openMenu() === "more"}
                  onClick={toggleMore}
                >
                  <span class="nav-more-ellipsis" aria-hidden="true">…</span> More
                </button>
                <Show when={openMenu() === "more"}>
                  <div class="header-menu nav-more-menu" role="menu" aria-label="More navigation">
                    <For each={hiddenItems()}>
                      {(item) => (
                        <A
                          href={item.href}
                          end={item.end}
                          class="menu-item"
                          activeClass="menu-item-active"
                          role="menuitem"
                          onClick={closeMenus}
                        >
                          <span class="menu-item-label">
                            {item.icon}
                            {item.label}
                          </span>
                        </A>
                      )}
                    </For>
                  </div>
                </Show>
              </div>
            </Show>
          </nav>
          <div class="header-nav-measure" ref={measureRef} aria-hidden="true">
            <For each={props.items}>
              {(item) => (
                <span class="nav-link" data-measure-nav="true">
                  {item.icon}
                  {item.label}
                </span>
              )}
            </For>
            <span class="nav-link" data-measure-more="true">
              <span class="nav-more-ellipsis">…</span> More
            </span>
          </div>
        </div>

        <NotificationBell />
        <UserMenu
          open={openMenu() === "user"}
          onToggle={toggleUser}
          onClose={closeMenus}
        />
      </div>
    </header>
  );
}
