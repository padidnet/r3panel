import { createSignal } from "solid-js";
import {
  accountFromPath,
  activeAccountPreference,
  clearActiveAccountPreference,
  forgetAccount,
  rememberAccount,
  setActiveAccountPreference,
} from "./accounts";
import { ApiError, api, onUnauthorized, setActiveAccount, setCsrfToken } from "./api";
import { loadBranding } from "./branding";
import type { LoginResponse, User } from "./types";
import { stripBase } from "./base";

export interface Session {
  user: User;
  csrf: string;
}

const [session, setSession] = createSignal<Session | null>(null);
const [ready, setReady] = createSignal(false);
let bootstrapped = false;

onUnauthorized(() => {
  const account = session()?.user.username;
  setSession(null);
  setCsrfToken("");
  setActiveAccount("");
  if (account) forgetAccount(account);
});

export { session, ready };

export function isRoot(): boolean {
  return session()?.user.role === "root";
}

export function currentUser(): User | null {
  return session()?.user ?? null;
}

export async function bootstrap(): Promise<void> {
  if (bootstrapped) return;
  bootstrapped = true;
  try {
    const brand = loadBranding();
    if (stripBase(location.pathname) === "/add-account") {
      setActiveAccount("");
      setSession(null);
      setCsrfToken("");
      await brand;
      return;
    }
    const selected = accountFromPath() || activeAccountPreference();
    setActiveAccount(selected);
    try {
      const me = await api.get<LoginResponse>("/v1/auth/me");
      setCsrfToken(me.csrf);
      setSession({ user: me.user, csrf: me.csrf });
      setActiveAccount(me.user.username);
      setActiveAccountPreference(me.user.username);
      rememberAccount(me.user, false);
    } catch (failure) {
      setSession(null);
      setCsrfToken("");
      setActiveAccount("");
      if (selected && failure instanceof ApiError && failure.status === 401) {
        forgetAccount(selected);
      }
    }
    await brand;
  } finally {
    setReady(true);
  }
}

export async function refreshMe(): Promise<void> {
  const me = await api.get<LoginResponse>("/v1/auth/me");
  setCsrfToken(me.csrf);
  setSession({ user: me.user, csrf: me.csrf });
  setActiveAccount(me.user.username);
  setActiveAccountPreference(me.user.username);
  rememberAccount(me.user, false);
}

export async function login(
  username: string,
  password: string,
  totpCode?: string,
): Promise<LoginResponse> {
  const body = totpCode && totpCode.trim()
    ? { username, password, totp_code: totpCode.trim() }
    : { username, password };
  const result = await api.post<LoginResponse>("/v1/auth/login", body);
  setCsrfToken(result.csrf);
  setActiveAccount(result.user.username);
  setActiveAccountPreference(result.user.username);
  rememberAccount(result.user, true);
  setSession({ user: result.user, csrf: result.csrf });
  return result;
}

export async function logout(): Promise<void> {
  const account = session()?.user.username || "";
  try {
    await api.post("/v1/auth/logout");
  } finally {
    setSession(null);
    setCsrfToken("");
    setActiveAccount("");
    if (account) {
      forgetAccount(account);
      clearActiveAccountPreference(account);
    }
  }
}
