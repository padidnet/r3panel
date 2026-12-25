import type {
  ActionLink,
  AdminerModel,
  DataPageModel,
  NavigateFn,
  StructurePageModel,
  StructureSection,
} from "./types";

function directChildren<T extends Element>(parent: Element, selector: string): T[] {
  return Array.from(parent.children).filter((child) => child.matches(selector)) as T[];
}

function prepareTableList(tables: HTMLUListElement): number {
  const items = Array.from(tables.querySelectorAll("li"));
  let count = 0;
  for (const item of items) {
    const select = item.querySelector<HTMLAnchorElement>("a.select");
    const structure = item.querySelector<HTMLAnchorElement>("a.structure");
    if (!select && !structure) continue;
    count++;
    const active =
      Boolean(select?.classList.contains("active")) ||
      Boolean(structure?.classList.contains("active"));
    if (select && structure) {
      const name = (structure.textContent || "").trim();
      const structureActive = structure.classList.contains("active");
      select.textContent = name;
      select.title = `Browse ${name}`;
      select.className = `r3-table-link${active ? " active" : ""}`;
      select.setAttribute("aria-label", `Browse table ${name}`);
      const editHref = structure.getAttribute("href") || "";
      try {
        const editUrl = new URL(editHref, location.href);
        editUrl.searchParams.delete("table");
        editUrl.searchParams.set("create", name);
        structure.setAttribute("href", editUrl.pathname + editUrl.search);
      } catch {
        // Keep the original href if URL parsing fails.
      }
      structure.textContent = "";
      structure.title = `Edit table ${name}`;
      structure.setAttribute("aria-label", `Edit table ${name}`);
      structure.className =
        "r3-table-structure r3-table-edit" + (structureActive ? " active" : "");
    } else if (select) {
      select.className = `r3-table-link${select.classList.contains("active") ? " active" : ""}`;
    } else if (structure) {
      structure.className = `r3-table-link${structure.classList.contains("active") ? " active" : ""}`;
    }
  }
  return count;
}

function extractActionLinks(container: Element | null): ActionLink[] {
  if (!container) return [];
  const links = Array.from(container.querySelectorAll<HTMLAnchorElement>("a"));
  return links.map((link) => {
    const href = link.getAttribute("href") || link.href;
    let kind: ActionLink["kind"] = "other";
    let label = (link.textContent || "").trim();
    if (href.includes("create=")) {
      kind = "create";
      label = "New table";
    } else if (href.includes("sql=")) {
      kind = "query";
      label = "New query";
    } else if (href.includes("import=")) {
      kind = "import";
      label = "Import";
    } else if (href.includes("dump=") || href.includes("export=")) {
      kind = "export";
      label = "Export";
    }
    return { href, label, kind };
  });
}

function addActionRowButton(breadcrumb: HTMLElement | null, href: string): void {
  if (!breadcrumb) return;
  const button = document.createElement("a");
  button.className = "btn btn-primary btn-sm r3-add-row-button r3-breadcrumb-add-row";
  button.href = href;
  button.textContent = "Add row";
  button.title = "Insert a new row";
  breadcrumb.appendChild(button);
}

function prepareStructurePage(
  content: HTMLElement,
): StructurePageModel | null {
  let columnsPanel: HTMLElement | null = null;
  const sectionPanels: Array<{ key: string; panel: HTMLElement; heading: HTMLElement }> = [];
  for (const child of Array.from(content.children)) {
    if (!(child instanceof HTMLElement) || child.tagName !== "DIV") continue;
    if (child.classList.contains("scrollable") && !columnsPanel) {
      columnsPanel = child;
      continue;
    }
    const heading = child.querySelector<HTMLElement>(":scope > h3");
    if (!heading) continue;
    const key = heading.id === "foreign-keys" ? "foreign" : heading.id;
    if (["indexes", "foreign", "checks", "triggers"].includes(key)) {
      sectionPanels.push({ key, panel: child, heading });
    }
  }
  if (!sectionPanels.length || !columnsPanel) return null;

  columnsPanel.classList.add("r3-structure-panel", "r3-structure-section-panel");
  const structureTable = columnsPanel.querySelector("table");
  const columnCount = structureTable ? structureTable.querySelectorAll("tbody tr").length : 0;
  structureTable?.classList.add("r3-structure-grid");

  const labels: Record<string, string> = {
    indexes: "Indexes",
    foreign: "Foreign keys",
    checks: "Checks",
    triggers: "Triggers",
  };
  const empties: Record<string, string> = {
    indexes: "No secondary indexes defined.",
    foreign: "No foreign keys defined.",
    checks: "No checks defined.",
    triggers: "No triggers defined.",
  };
  const sectionLabels: Record<string, string> = {
    indexes: "Manage indexes",
    foreign: "Add foreign key",
    checks: "Add check",
    triggers: "Add trigger",
  };
  const sections: StructureSection[] = [
    { key: "columns", label: "Columns", count: columnCount, panel: columnsPanel },
  ];
  for (const item of sectionPanels) {
    const count = item.panel.querySelectorAll("table tr, ul li").length;
    item.panel.classList.add("r3-structure-section-panel");
    item.heading.hidden = true;
    for (const link of Array.from(item.panel.querySelectorAll<HTMLAnchorElement>("p.links a"))) {
      link.textContent = sectionLabels[item.key] || link.textContent;
      link.classList.add("r3-panel-action");
    }
    if (!item.panel.querySelector("table, ul, ol")) {
      const empty = document.createElement("p");
      empty.className = "r3-panel-empty";
      empty.textContent = empties[item.key] || "No entries.";
      item.panel.insertBefore(empty, item.panel.firstChild);
    }
    sections.push({
      key: item.key,
      label: labels[item.key] || item.key,
      count,
      panel: item.panel,
    });
  }
  const tabsHost = document.createElement("div");
  tabsHost.className = "r3-section-tabs-host";
  columnsPanel.parentNode?.insertBefore(tabsHost, columnsPanel);
  return { tabsHost, sections };
}

function setupDataCellNavigation(table: HTMLTableElement, navigate: NavigateFn): void {
  const openCell = (cell: HTMLTableCellElement): boolean => {
    const href = cell.getAttribute("data-r3-edit-href");
    if (!href) return false;
    navigate(new URL(href, location.href).href, { push: true, scroll: 0 });
    return true;
  };
  table.addEventListener("click", (event) => {
    const target = event.target instanceof Element ? event.target : null;
    const cell = target?.closest<HTMLTableCellElement>("td.r3-data-cell");
    if (!cell || !target) return;
    if (target.closest("a, button, input, select, textarea, label")) return;
    if (window.getSelection && String(window.getSelection()).length) return;
    if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
    if (openCell(cell)) event.preventDefault();
  });
  table.addEventListener("keydown", (event) => {
    if (event.key !== "Enter") return;
    const target = event.target instanceof Element ? event.target : null;
    const cell = target?.closest<HTMLTableCellElement>("td.r3-data-cell");
    if (!cell) return;
    if (openCell(cell)) event.preventDefault();
  });
}

function prepareDataPage(
  filterForm: HTMLFormElement,
  resultForm: HTMLFormElement,
  queryLine: HTMLElement | null,
  navigate: NavigateFn,
): DataPageModel | null {
  const workspace = document.createElement("div");
  workspace.className = "r3-data-workspace";
  resultForm.parentNode?.insertBefore(workspace, resultForm);
  filterForm.remove();
  queryLine?.remove();
  resultForm.classList.add("r3-result-form");
  workspace.appendChild(resultForm);

  for (const paragraph of Array.from(resultForm.querySelectorAll("p"))) {
    if (paragraph.querySelector('a[href="#import"]')) paragraph.remove();
  }

  let footer = resultForm.querySelector<HTMLElement>(".footer");
  if (footer) {
    let kept = 0;
    for (const fieldset of Array.from(footer.querySelectorAll("fieldset"))) {
      if (
        fieldset.querySelector(
          'input[name="edit"], input[name="clone"], input[name="delete"]',
        )
      ) {
        kept++;
      } else {
        fieldset.remove();
      }
    }
    if (kept) {
      footer.classList.add("r3-result-footer");
    } else {
      footer.remove();
      footer = null;
    }
  }

  const table = resultForm.querySelector<HTMLTableElement>("#table");
  if (!table || !table.querySelector('tbody td[id^="val["]')) {
    const message = resultForm.querySelector<HTMLElement>(".message");
    if (message) {
      message.classList.add("r3-data-empty");
      if (/^No rows\.?$/i.test((message.textContent || "").trim())) {
        message.textContent = "No rows in this table.";
      }
    }
    return null;
  }

  table.classList.add("r3-data-grid");
  const wrap = table.closest<HTMLElement>(".scrollable");
  wrap?.classList.add("r3-data-grid-wrap");
  const rows = Array.from(table.querySelectorAll<HTMLTableRowElement>("tbody tr"));
  rows.forEach((row, rowIndex) => {
    const firstCell = row.querySelector<HTMLTableCellElement>("td:first-child");
    if (firstCell) firstCell.dataset.r3Row = String(rowIndex + 1);
    const edit = row.querySelector<HTMLAnchorElement>("a.edit");
    const href = edit?.getAttribute("href") || "";
    for (const cell of Array.from(row.children)) {
      if (!(cell instanceof HTMLTableCellElement)) continue;
      if (!cell.id.startsWith("val[")) continue;
      cell.classList.add("r3-data-cell");
      cell.title = "Click to edit row";
      if (href) {
        cell.setAttribute("data-r3-edit-href", href);
        cell.tabIndex = 0;
      }
    }
  });
  setupDataCellNavigation(table, navigate);

  const paginationHost = document.createElement("div");
  paginationHost.className = "r3-pagination-host";
  if (footer && footer.parentNode === resultForm) {
    resultForm.insertBefore(paginationHost, footer);
  } else {
    resultForm.appendChild(paginationHost);
  }
  return { resultForm, rows, paginationHost };
}

function prepareTablePage(
  content: HTMLElement,
  breadcrumb: HTMLElement | null,
  navigate: NavigateFn,
): { kind: "data" | "structure" | "generic"; dataPage: DataPageModel | null; structurePage: StructurePageModel | null } | null {
  const actionBar = directChildren<HTMLElement>(content, "p.links")[0] || null;
  if (!actionBar) return null;
  const links = Array.from(actionBar.querySelectorAll<HTMLAnchorElement>(":scope > a"));
  if (!links.length) return null;
  let selectLink: HTMLAnchorElement | null = null;
  let structureLink: HTMLAnchorElement | null = null;
  let addRowLink: HTMLAnchorElement | null = null;
  for (const link of links) {
    const href = link.getAttribute("href") || "";
    if (!selectLink && /[?&]select=/.test(href)) selectLink = link;
    else if (!structureLink && /[?&]table=/.test(href)) structureLink = link;
    else if (!addRowLink && /[?&]edit=/.test(href)) addRowLink = link;
  }
  if (!selectLink && !structureLink) return null;

  const addRowHref = addRowLink?.getAttribute("href") || "";
  if (addRowHref) addActionRowButton(breadcrumb, addRowHref);

  const heading = directChildren<HTMLElement>(content, "h2")[0] || null;
  heading?.remove();
  actionBar.remove();

  const structurePage = prepareStructurePage(content);
  if (structurePage) {
    return { kind: "structure", dataPage: null, structurePage };
  }

  let filterForm: HTMLFormElement | null = null;
  let resultForm: HTMLFormElement | null = null;
  let queryLine: HTMLElement | null = null;
  for (const child of Array.from(content.children)) {
    if (!(child instanceof HTMLElement)) continue;
    if (child.tagName === "FORM" && child.id === "form") {
      filterForm = child as HTMLFormElement;
    } else if (child.tagName === "P" && child.querySelector(":scope > code.sql")) {
      queryLine = child;
    } else if (
      child.tagName === "FORM" &&
      (child.getAttribute("method") || "").toLowerCase() === "post" &&
      (child.querySelector("#table") || child.querySelector(".footer") || child.querySelector(".message"))
    ) {
      resultForm = child as HTMLFormElement;
    }
  }
  if (filterForm && resultForm) {
    const dataPage = prepareDataPage(filterForm, resultForm, queryLine, navigate);
    return { kind: "data", dataPage, structurePage: null };
  }
  return { kind: "generic", dataPage: null, structurePage: null };
}

function prepareCreateTable(content: HTMLElement): void {
  const params = new URLSearchParams(location.search);
  if (params.get("create") !== "" || params.has("table")) return;
  const form = content.querySelector<HTMLFormElement>("form#form") || document.getElementById("form");
  if (!(form instanceof HTMLFormElement) || form.dataset.r3CreateReady === "1") return;
  if (!form.querySelector('input[name^="fields["][name$="][field]"]')) return;
  form.dataset.r3CreateReady = "1";
  const engine = form.querySelector<HTMLSelectElement>('select[name="Engine"]');
  if (engine) {
    for (const option of Array.from(engine.options)) {
      if (option.value === "InnoDB") {
        option.textContent = "InnoDB (MySQL default)";
        if (!engine.value) engine.value = "InnoDB";
        break;
      }
    }
  }
  const hint = document.createElement("p");
  hint.className = "r3-create-hint";
  hint.textContent =
    "InnoDB is selected by default (MySQL-compatible storage engine). Add at least one column before saving.";
  form.insertBefore(hint, form.firstChild);
  const error = document.createElement("p");
  error.id = "r3-create-column-error";
  error.className = "r3-create-error";
  error.setAttribute("role", "alert");
  error.hidden = true;
  form.insertBefore(error, hint.nextSibling);
  form.addEventListener(
    "submit",
    (event) => {
      if (engine && !engine.value) engine.value = "InnoDB";
      const inputs = Array.from(
        form.querySelectorAll<HTMLInputElement>('input[name^="fields["][name$="][field]"]'),
      );
      const hasColumn = inputs.some((input) => input.value.trim() !== "");
      if (!hasColumn) {
        event.preventDefault();
        event.stopImmediatePropagation();
        error.textContent = "Add at least one column name before saving the table.";
        error.hidden = false;
        inputs[0]?.focus();
      }
    },
    true,
  );
}

export function prepareModel(navigate: NavigateFn): AdminerModel | null {
  const content = document.getElementById("content");
  const foot = document.getElementById("foot");
  const menu = document.getElementById("menu");
  if (!(content instanceof HTMLElement) || !foot || !menu) return null;

  const forms = Array.from(foot.querySelectorAll<HTMLFormElement>("form"));
  const dbForm =
    forms.find((form) => form.querySelector('select[name="db"]')) || null;
  const langForm =
    forms.find((form) => form.querySelector('select[name="lang"]')) || null;
  const logoutForm =
    foot.querySelector(".logout")?.closest("form") ||
    forms.find((form) => form.querySelector("#logout")) ||
    null;
  const username =
    (foot.querySelector(".logout span")?.textContent || "").trim() || "";
  const donationHref =
    foot.querySelector<HTMLAnchorElement>("#donation")?.getAttribute("href") || "";
  const tables = foot.querySelector<HTMLUListElement>("#tables");
  const actionsEl = menu.querySelector("p.links");
  const actions = extractActionLinks(actionsEl);
  const logins = document.getElementById("logins");
  const hasNavigation = Boolean(
    dbForm || tables || actions.length || logoutForm || logins?.querySelector("a"),
  );
  const loginPage = !hasNavigation;

  const breadcrumb = content.querySelector<HTMLElement>("#breadcrumb");
  const tablePage = loginPage ? null : prepareTablePage(content, breadcrumb, navigate);
  if (!tablePage || tablePage.kind === "generic") prepareCreateTable(content);

  const tableCount = tables ? prepareTableList(tables) : 0;

  // Detach the old Adminer chrome; the needed forms/table list live on in the
  // model and are portaled into the Solid shell below.
  foot.remove();

  return {
    loginPage,
    username,
    donationHref,
    dbSelect: dbForm?.querySelector<HTMLSelectElement>('select[name="db"]') || null,
    dbForm,
    langSelect: langForm?.querySelector<HTMLSelectElement>('select[name="lang"]') || null,
    langForm,
    logoutForm,
    tables,
    tableCount,
    logins: logins && logins.querySelector("a") ? logins : null,
    actions,
    breadcrumb,
    content,
    dataPage: tablePage?.dataPage || null,
    structurePage: tablePage?.structurePage || null,
  };
}
