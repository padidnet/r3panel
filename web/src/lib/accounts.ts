import { createSignal } from "solid-js";
import type { PanelRole } from "./role";
import { stripBase } from "./base";

export interface SavedAccount {
  username: string;
  display_name: string;
  email: string;
  role: PanelRole;
}

export interface AccountIdentity {
  username: string;
  display_name?: string;
  email?: string;
  role?: string;
}

const ACCOUNTS_KEY = "r3panel.accounts";
const ACTIVE_ACCOUNT_KEY = "r3panel.activeAccount";

function normalizeRole(value: unknown): PanelRole {
  return value === "root" ? "root" : "user";
}

function parseAccount(value: unknown): SavedAccount | null {
  if (!value || typeof value !== "object") return null;
  const record = value as Record<string, unknown>;
  if (typeof record.username !== "string") return null;
  const username = record.username.trim().toLowerCase();
  if (!/^[a-z0-9][a-z0-9_-]{1,31}$/.test(username)) return null;
  return {
    username,
    display_name: typeof record.display_name === "string" ? record.display_name : "",
    email: typeof record.email === "string" ? record.email : "",
    role: normalizeRole(record.role),
  };
}

function toSavedAccount(user: AccountIdentity): SavedAccount | null {
  return parseAccount(user);
}

function readAccounts(): SavedAccount[] {
  try {
    const raw = localStorage.getItem(ACCOUNTS_KEY);
    if (!raw) return [];
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    const seen = new Set<string>();
    const accounts: SavedAccount[] = [];
    for (const item of parsed) {
      const account = parseAccount(item);
      if (!account || seen.has(account.username)) continue;
      seen.add(account.username);
      accounts.push(account);
    }
    return accounts;
  } catch {
    return [];
  }
}

function persistAccounts(accounts: SavedAccount[]): void {
  try {
    localStorage.setItem(ACCOUNTS_KEY, JSON.stringify(accounts));
  } catch {
    // Keep the in-memory list when storage is unavailable.
  }
}

const [savedAccounts, setSavedAccounts] = createSignal<SavedAccount[]>(readAccounts());

export { savedAccounts };

export function rememberAccount(user: AccountIdentity, promote = false): void {
  const account = toSavedAccount(user);
  if (!account) return;
  setSavedAccounts((previous) => {
    const exists = previous.some((item) => item.username === account.username);
    const rest = previous.filter((item) => item.username !== account.username);
    const next =
      exists && !promote
        ? previous.map((item) => (item.username === account.username ? account : item))
        : [account, ...rest];
    persistAccounts(next);
    return next;
  });
}

export function forgetAccount(username: string): void {
  const key = username.trim().toLowerCase();
  if (!key) return;
  setSavedAccounts((previous) => {
    const next = previous.filter((item) => item.username !== key);
    persistAccounts(next);
    return next;
  });
  clearActiveAccountPreference(key);
}

export function accountFromPath(pathname = location.pathname): string {
  const parts = stripBase(pathname).split("/").filter(Boolean);
  if ((parts[0] === "root" || parts[0] === "user") && parts[1]) {
    try {
      return decodeURIComponent(parts[1]).trim().toLowerCase();
    } catch {
      return "";
    }
  }
  return "";
}

export function activeAccountPreference(): string {
  try {
    return (localStorage.getItem(ACTIVE_ACCOUNT_KEY) || "").trim().toLowerCase();
  } catch {
    return "";
  }
}

export function setActiveAccountPreference(username: string): void {
  try {
    const key = username.trim().toLowerCase();
    if (key) localStorage.setItem(ACTIVE_ACCOUNT_KEY, key);
    else localStorage.removeItem(ACTIVE_ACCOUNT_KEY);
  } catch {
    // Ignore storage failures.
  }
}

export function clearActiveAccountPreference(username?: string): void {
  try {
    const key = username?.trim().toLowerCase();
    if (!key || activeAccountPreference() === key) {
      localStorage.removeItem(ACTIVE_ACCOUNT_KEY);
    }
  } catch {
    // Ignore storage failures.
  }
}
