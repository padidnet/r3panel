import {
  For,
  Show,
  createEffect,
  createMemo,
  createSignal,
  onCleanup,
  onMount,
  type JSX,
} from "solid-js";
import { Portal } from "solid-js/web";
import { Logo } from "../components/Logo";
import { Avatar } from "../components/Avatar";
import { Button } from "../components/ui/Button";
import { Badge, TabBar } from "../components/ui/Feedback";
import { branding } from "../lib/branding";
import type { ActionLink, AdminerModel, StructureSection } from "./types";

function SidebarIcon() {
  return (
    <svg viewBox="0 0 16 16" fill="none" aria-hidden="true">
      <rect x="2" y="2.5" width="12" height="11" rx="2" stroke="currentColor" stroke-width="1.6" />
      <path d="M6 2.5v11" stroke="currentColor" stroke-width="1.6" />
    </svg>
  );
}

function ChevronIcon() {
  return (
    <svg viewBox="0 0 16 16" fill="none" aria-hidden="true">
      <path d="m4 6 4 4 4-4" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" />
    </svg>
  );
}

function SearchIcon() {
  return (
    <svg viewBox="0 0 16 16" fill="none" aria-hidden="true">
      <circle cx="7" cy="7" r="4.2" stroke="currentColor" stroke-width="1.6" />
      <path d="m10.2 10.2 3.3 3.3" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" />
    </svg>
  );
}

function RefreshIcon() {
  return (
    <svg viewBox="0 0 16 16" fill="none" aria-hidden="true">
      <path d="M13 8a5 5 0 1 1-1.4-3.5M13 2.5V5h-2.5" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" />
    </svg>
  );
}

interface DropdownOption {
  value: string;
  label: string;
  group?: string;
}

function readOptions(select: HTMLSelectElement, skipEmpty = false): DropdownOption[] {
  const result: DropdownOption[] = [];
  for (const child of Array.from(select.children)) {
    if (child instanceof HTMLOptGroupElement) {
      for (const option of Array.from(child.children)) {
        if (!(option instanceof HTMLOptionElement)) continue;
        if (skipEmpty && option.value === "") continue;
        result.push({ value: option.value, label: (option.textContent || "").trim() || option.value, group: child.label });
      }
    } else if (child instanceof HTMLOptionElement) {
      if (skipEmpty && child.value === "") continue;
      result.push({ value: child.value, label: (child.textContent || "").trim() || child.value });
    }
  }
  return result;
}

function Dropdown(props: {
  options: DropdownOption[];
  value: string;
  placeholder?: string;
  ariaLabel: string;
  class?: string;
  onChange: (value: string) => void;
}) {
  const [open, setOpen] = createSignal(false);
  let wrap!: HTMLDivElement;
  onMount(() => {
    const onDocClick = (event: MouseEvent) => {
      if (!wrap.contains(event.target as Node)) setOpen(false);
    };
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") setOpen(false);
    };
    document.addEventListener("click", onDocClick);
    document.addEventListener("keydown", onKey);
    onCleanup(() => {
      document.removeEventListener("click", onDocClick);
      document.removeEventListener("keydown", onKey);
    });
  });
  const currentLabel = () => {
    const found = props.options.find((option) => option.value === props.value);
    return found ? found.label : props.placeholder || "Select";
  };
  let lastGroup = "";
  return (
    <div class={`r3-dropdown${props.class ? ` ${props.class}` : ""}${open() ? " open" : ""}`} ref={wrap}>
      <button
        type="button"
        class="input r3-dropdown-button"
        aria-haspopup="listbox"
        aria-expanded={open() ? "true" : "false"}
        aria-label={props.ariaLabel}
        onClick={(event) => {
          event.stopPropagation();
          setOpen(!open());
        }}
      >
        <span class="r3-dropdown-value">{currentLabel()}</span>
        <span class="r3-dropdown-chevron"><ChevronIcon /></span>
      </button>
      <Show when={open()}>
        <div class="header-menu r3-dropdown-menu" role="listbox" onClick={(event) => event.stopPropagation()}>
          <For each={props.options}>
            {(option) => {
              const hasGroup = Boolean(option.group);
              const showGroup = hasGroup && option.group !== lastGroup;
              if (hasGroup && showGroup) lastGroup = option.group || "";
              if (!hasGroup) lastGroup = "";
              return (
                <>
                  <Show when={showGroup}>
                    <div class="user-menu-role-label r3-dropdown-group">{option.group}</div>
                  </Show>
                  <button
                    type="button"
                    class={`menu-item r3-dropdown-option${option.value === props.value ? " selected" : ""}`}
                    role="option"
                    aria-selected={option.value === props.value ? "true" : "false"}
                    onClick={() => {
                      setOpen(false);
                      if (option.value !== props.value) props.onChange(option.value);
                    }}
                  >
                    {option.label}
                  </button>
                </>
              );
            }}
          </For>
        </div>
      </Show>
    </div>
  );
}

function NativeSelectPicker(props: {
  select: HTMLSelectElement;
  label: string;
  placeholder?: string;
  skipEmpty?: boolean;
  class?: string;
}) {
  const options = readOptions(props.select, props.skipEmpty);
  const [value, setValue] = createSignal(props.select.value);
  const choose = (next: string) => {
    if (next === value()) return;
    setValue(next);
    props.select.value = next;
    props.select.dispatchEvent(new Event("change", { bubbles: true }));
  };
  return (
    <Dropdown
      options={options}
      value={value()}
      placeholder={props.placeholder}
      ariaLabel={props.label}
      class={props.class}
      onChange={choose}
    />
  );
}

function UserMenu(props: { model: AdminerModel }) {
  const [open, setOpen] = createSignal(false);
  let wrap!: HTMLDivElement;
  onMount(() => {
    const onDocClick = (event: MouseEvent) => {
      if (!wrap.contains(event.target as Node)) setOpen(false);
    };
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") setOpen(false);
    };
    document.addEventListener("click", onDocClick);
    document.addEventListener("keydown", onKey);
    onCleanup(() => {
      document.removeEventListener("click", onDocClick);
      document.removeEventListener("keydown", onKey);
    });
  });
  const username = () => props.model.username || "Account";
  return (
    <div class="user-menu r3-user-menu" ref={wrap}>
      <button
        type="button"
        class="user-menu-trigger"
        aria-haspopup="menu"
        aria-expanded={open() ? "true" : "false"}
        onClick={(event) => {
          event.stopPropagation();
          setOpen(!open());
        }}
      >
        <Avatar name={username()} />
        <span class="user-menu-copy">
          <span class="user-menu-name">{username()}</span>
        </span>
        <span class="user-menu-chevron"><ChevronIcon /></span>
      </button>
      <Show when={open()}>
        <div class="header-menu user-menu-panel" role="menu" onClick={(event) => event.stopPropagation()}>
          <Show when={props.model.langSelect}>
            {(select) => (
              <div class="r3-dropdown-row">
                <span class="user-menu-role-label">Language</span>
                <NativeSelectPicker select={select()} label="Language" class="r3-lang-picker" />
              </div>
            )}
          </Show>
          <div class="user-menu-divider" aria-hidden="true" />
          <Show when={props.model.donationHref}>
            <a class="menu-item" href={props.model.donationHref} target="_blank" rel="noreferrer noopener">
              ♥ Donate to Adminer
            </a>
          </Show>
        </div>
      </Show>
    </div>
  );
}

function Sidebar(props: { model: AdminerModel }) {
  const [query, setQuery] = createSignal("");
  const [shown, setShown] = createSignal(props.model.tableCount);
  const [tablesCollapsed, setTablesCollapsed] = createSignal(false);
  const [loginsCollapsed, setLoginsCollapsed] = createSignal(false);
  const [actionsOpen, setActionsOpen] = createSignal(false);
  let actionsWrap!: HTMLDivElement;
  let tablesHost!: HTMLDivElement;
  let loginsHost!: HTMLDivElement;

  onMount(() => {
    if (props.model.tables) {
      tablesHost.appendChild(props.model.tables);
      props.model.tables.hidden = props.model.tableCount === 0;
    }
    if (props.model.logins) loginsHost.appendChild(props.model.logins);
    const onDocClick = (event: MouseEvent) => {
      if (!actionsWrap.contains(event.target as Node)) setActionsOpen(false);
    };
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") setActionsOpen(false);
    };
    document.addEventListener("click", onDocClick);
    document.addEventListener("keydown", onKey);
    onCleanup(() => {
      document.removeEventListener("click", onDocClick);
      document.removeEventListener("keydown", onKey);
    });
  });

  const filterTables = (value: string) => {
    setQuery(value);
    if (!props.model.tables) {
      setShown(0);
      return;
    }
    const needle = value.trim().toLowerCase();
    let count = 0;
    for (const item of Array.from(props.model.tables.querySelectorAll("li"))) {
      const match = !needle || (item.textContent || "").toLowerCase().includes(needle);
      item.hidden = !match;
      if (match) count++;
    }
    setShown(count);
  };
  const emptyText = () => {
    if (props.model.tableCount === 0) return "No tables in this database.";
    if (shown() === 0) return "No matching tables.";
    return "";
  };
  const renderAction = (action: ActionLink) => (
    <a
      class={`r3-action-link r3-action-${action.kind}`}
      href={action.href}
      onClick={() => setActionsOpen(false)}
    >
      {action.label}
    </a>
  );

  return (
    <aside id="r3-sidebar" class="r3-sidebar" aria-label="Database navigation">
      <div class="r3-sidebar-tools">
        <div class="r3-sidebar-search">
          <span class="r3-sidebar-search-icon" aria-hidden="true"><SearchIcon /></span>
          <input
            type="search"
            placeholder="Search tables"
            aria-label="Search tables"
            value={query()}
            onInput={(event) => filterTables(event.currentTarget.value)}
          />
          <Button
            type="button"
            variant="ghost"
            size="sm"
            class="r3-icon-button r3-sidebar-refresh"
            title="Refresh"
            aria-label="Refresh"
            icon={<RefreshIcon />}
            onClick={() => location.reload()}
          />
          <Show when={props.model.actions.length > 0}>
            <div class="r3-new-menu" ref={actionsWrap}>
              <Button
                type="button"
                variant="ghost"
                size="sm"
                class="r3-new-button"
                aria-haspopup="menu"
                aria-expanded={actionsOpen() ? "true" : "false"}
                aria-label="More actions"
                title="Actions"
                onClick={(event) => {
                  event.stopPropagation();
                  setActionsOpen(!actionsOpen());
                }}
              >
                <span class="r3-new-ellipsis" aria-hidden="true">…</span>
              </Button>
              <Show when={actionsOpen()}>
                <div class="r3-new-menu-list" role="menu">
                  <For each={props.model.actions}>{(action) => renderAction(action)}</For>
                </div>
              </Show>
            </div>
          </Show>
        </div>
      </div>

      <div class="r3-sidebar-section">
        <button
          type="button"
          class="r3-sidebar-section-toggle"
          aria-expanded={tablesCollapsed() ? "false" : "true"}
          onClick={() => setTablesCollapsed(!tablesCollapsed())}
        >
          <span>Tables</span>
          <Badge tone="neutral">{props.model.tableCount}</Badge>
        </button>
        <div class="r3-sidebar-section-body" hidden={tablesCollapsed()}>
          <div ref={tablesHost} />
          <Show when={emptyText()}>
            <div class="r3-sidebar-empty">{emptyText()}</div>
          </Show>
        </div>
      </div>

      <Show when={props.model.logins}>
        <div class="r3-sidebar-section r3-sidebar-logins">
          <button
            type="button"
            class="r3-sidebar-section-toggle"
            aria-expanded={loginsCollapsed() ? "false" : "true"}
            onClick={() => setLoginsCollapsed(!loginsCollapsed())}
          >
            <span>Logins</span>
          </button>
          <div class="r3-sidebar-section-body" ref={loginsHost} hidden={loginsCollapsed()} />
        </div>
      </Show>
    </aside>
  );
}

function pageItems(pages: number, current: number): Array<number | "ellipsis"> {
  if (pages <= 7) return Array.from({ length: pages }, (_, index) => index);
  const items: Array<number | "ellipsis"> = [0];
  const start = Math.max(1, current - 1);
  const end = Math.min(pages - 2, current + 1);
  if (start > 1) items.push("ellipsis");
  for (let page = start; page <= end; page++) items.push(page);
  if (end < pages - 2) items.push("ellipsis");
  items.push(pages - 1);
  return items;
}

function Pagination(props: { rows: HTMLTableRowElement[] }) {
  const [pageSize, setPageSize] = createSignal(25);
  const [page, setPage] = createSignal(0);
  const total = () => props.rows.length;
  const pages = createMemo(() => Math.max(1, Math.ceil(total() / pageSize())));
  const safePage = () => Math.min(Math.max(0, page()), pages() - 1);
  const rangeStart = () => safePage() * pageSize();
  const rangeEnd = () => Math.min(total(), rangeStart() + pageSize());
  const items = createMemo(() => pageItems(pages(), safePage()));

  createEffect(() => {
    const start = rangeStart();
    const end = rangeEnd();
    props.rows.forEach((row, index) => {
      row.hidden = index < start || index >= end;
    });
  });

  const info = () => {
    if (total() === 0) return "No rows";
    return `Showing ${rangeStart() + 1}\u2013${rangeEnd()} of ${total()} rows`;
  };

  return (
    <div class="r3-data-pagination">
      <span class="r3-pagination-info">{info()}</span>
      <div class="r3-pagination-controls">
        <label class="r3-page-size">
          Rows per page
          <select
            aria-label="Rows per page"
            value={String(pageSize())}
            onChange={(event) => {
              setPageSize(Number(event.currentTarget.value) || 25);
              setPage(0);
            }}
          >
            <option value="25">25</option>
            <option value="50">50</option>
            <option value="100">100</option>
          </select>
        </label>
        <span class="r3-page-nav">
          <Button
            type="button"
            variant="secondary"
            size="sm"
            class="r3-page-button r3-page-prev"
            title="Previous page"
            aria-label="Previous page"
            disabled={safePage() === 0}
            onClick={() => setPage(Math.max(0, safePage() - 1))}
          >
            <span aria-hidden="true">‹</span>
          </Button>
          <span class="r3-page-numbers">
            <For each={items()}>
              {(item) =>
                item === "ellipsis" ? (
                  <span class="r3-page-ellipsis">…</span>
                ) : (
                  <Button
                    type="button"
                    variant={item === safePage() ? "primary" : "ghost"}
                    size="sm"
                    class={`r3-page-number${item === safePage() ? " active" : ""}`}
                    aria-current={item === safePage() ? "page" : undefined}
                    onClick={() => setPage(item)}
                  >
                    {item + 1}
                  </Button>
                )
              }
            </For>
          </span>
          <Button
            type="button"
            variant="secondary"
            size="sm"
            class="r3-page-button r3-page-next"
            title="Next page"
            aria-label="Next page"
            disabled={safePage() >= pages() - 1}
            onClick={() => setPage(Math.min(pages() - 1, safePage() + 1))}
          >
            <span aria-hidden="true">›</span>
          </Button>
        </span>
      </div>
    </div>
  );
}

function StructureTabs(props: { sections: StructureSection[] }) {
  const initial =
    props.sections.find(
      (section) =>
        location.hash === `#${section.key === "foreign" ? "foreign-keys" : section.key}`,
    )?.key ||
    props.sections[0]?.key ||
    "columns";
  const [active, setActive] = createSignal(initial);
  createEffect(() => {
    const activeKey = active();
    for (const section of props.sections) {
      section.panel.hidden = section.key !== activeKey;
    }
  });
  const tabs = () =>
    props.sections.map((section) => ({
      id: section.key,
      label: section.label,
      badge: section.count,
    }));
  return (
    <div class="r3-section-tabs-host" role="tablist" aria-label="Table structure sections">
      <TabBar tabs={tabs()} active={active()} onSelect={(id) => setActive(id)} />
    </div>
  );
}

function Header(props: {
  model: AdminerModel;
  sidebarOpen: () => boolean;
  onToggleSidebar: () => void;
}) {
  return (
    <header class="r3-adminer-header">
      <div class="r3-header-inner">
        <div class="r3-header-left">
          <Button
            type="button"
            variant="secondary"
            size="sm"
            class="r3-sidebar-toggle"
            title="Toggle sidebar"
            aria-label="Toggle sidebar"
            aria-expanded={props.sidebarOpen() ? "true" : "false"}
            icon={<SidebarIcon />}
            onClick={props.onToggleSidebar}
          />
          <span class="header-brand r3-brand" aria-label="r3panel Adminer">
            <span class="brand-mark">
              <Logo class="brand-logo" />
            </span>
            <span class="brand-copy">
              <strong class="brand-title">{branding().title}</strong>
              <span class="brand-description">Adminer</span>
            </span>
          </span>
          <Show when={props.model.dbSelect}>
            {(select) => (
              <div class="r3-db-picker">
                <span class="r3-db-label">Database:</span>
                <NativeSelectPicker
                  select={select()}
                  label="Database"
                  placeholder="Select database"
                  skipEmpty
                  class="r3-db-picker-select"
                />
              </div>
            )}
          </Show>
        </div>
        <div class="r3-header-right">
          <Show
            when={props.model.username}
            fallback={
              <Show when={props.model.langSelect}>
                {(select) => <NativeSelectPicker select={select()} label="Language" class="r3-lang-picker" />}
              </Show>
            }
          >
            <UserMenu model={props.model} />
          </Show>
        </div>
      </div>
    </header>
  );
}

export function AdminerApp(props: { model: AdminerModel }): JSX.Element {
  const model = props.model;
  const [sidebarCollapsed, setSidebarCollapsed] = createSignal(false);
  const [sidebarOpen, setSidebarOpen] = createSignal(false);
  let breadcrumbHost!: HTMLDivElement;
  let contentHost!: HTMLDivElement;
  let hiddenFormsHost!: HTMLDivElement;

  try {
    setSidebarCollapsed(localStorage.getItem("r3AdminerSidebarCollapsed") === "1");
  } catch {
    // Follow the default when storage is unavailable.
  }

  createEffect(() => {
    document.body.classList.add("r3-has-sidebar");
    document.body.classList.toggle("r3-sidebar-collapsed", sidebarCollapsed());
    document.body.classList.toggle("r3-sidebar-open", sidebarOpen());
  });
  onCleanup(() => {
    document.body.classList.remove("r3-has-sidebar", "r3-sidebar-collapsed", "r3-sidebar-open");
  });

  const toggleSidebar = () => {
    if (window.matchMedia("(max-width: 900px)").matches) {
      setSidebarOpen(!sidebarOpen());
      return;
    }
    const collapsed = !sidebarCollapsed();
    setSidebarCollapsed(collapsed);
    try {
      localStorage.setItem("r3AdminerSidebarCollapsed", collapsed ? "1" : "0");
    } catch {
      // Ignore storage errors.
    }
  };

  onMount(() => {
    if (model.breadcrumb && breadcrumbHost) breadcrumbHost.appendChild(model.breadcrumb);
    if (model.content && contentHost) contentHost.appendChild(model.content);
    if (hiddenFormsHost) {
      if (model.dbForm) hiddenFormsHost.appendChild(model.dbForm);
      if (model.langForm) hiddenFormsHost.appendChild(model.langForm);
      if (model.logoutForm) hiddenFormsHost.appendChild(model.logoutForm);
    }
  });

  if (model.loginPage) {
    return (
      <div class="login-screen r3-login-shell">
        <div class="r3-login-panel">
          <div class="login-brand" aria-label="r3panel Adminer">
            <span class="brand-mark login-brand-mark">
              <Logo class="login-logo" />
            </span>
            <div>
              <h1>{branding().title}</h1>
              <p>Adminer database manager</p>
            </div>
          </div>
          <div class="r3-login-content" ref={contentHost} />
        </div>
      </div>
    );
  }

  return (
    <div class="r3-adminer">
      <Header
        model={model}
        sidebarOpen={() => !sidebarCollapsed() || sidebarOpen()}
        onToggleSidebar={toggleSidebar}
      />
      <div class="r3-adminer-body">
        <Sidebar model={model} />
        <div class="r3-sidebar-backdrop" onClick={() => setSidebarOpen(false)} />
        <main class="r3-adminer-main">
          <div class="r3-pagebar" ref={breadcrumbHost} />
          <div class="r3-content-slot" ref={contentHost} />
        </main>
      </div>
      <div class="r3-native-forms" hidden ref={hiddenFormsHost} />
      <Show when={model.dataPage}>
        {(dataPage) => (
          <Show when={dataPage().paginationHost}>
            <Portal mount={dataPage().paginationHost}>
              <Pagination rows={dataPage().rows} />
            </Portal>
          </Show>
        )}
      </Show>
      <Show when={model.structurePage}>
        {(structurePage) => (
          <Portal mount={structurePage().tabsHost}>
            <StructureTabs sections={structurePage().sections} />
          </Portal>
        )}
      </Show>
    </div>
  );
}
