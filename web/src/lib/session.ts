import { createSignal } from "solid-js";
import { api, onUnauthorized, setCsrfToken } from "./api";
import { loadBranding } from "./branding";
import type { LoginResponse, User } from "./types";

export interface Session {
  user: User;
  csrf: string;
}

const [session, setSession] = createSignal<Session | null>(null);
const [ready, setReady] = createSignal(false);
let bootstrapped = false;

onUnauthorized(() => {
  setSession(null);
  setCsrfToken("");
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
    try {
      const me = await api.get<LoginResponse>("/v1/auth/me");
      setCsrfToken(me.csrf);
      setSession({ user: me.user, csrf: me.csrf });
    } catch {
      setSession(null);
      setCsrfToken("");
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
}

export async function login(username: string, password: string): Promise<void> {
  const result = await api.post<LoginResponse>("/v1/auth/login", { username, password });
  setCsrfToken(result.csrf);
  setSession({ user: result.user, csrf: result.csrf });
}

export async function logout(): Promise<void> {
  try {
    await api.post("/v1/auth/logout");
  } finally {
    setSession(null);
    setCsrfToken("");
  }
}
