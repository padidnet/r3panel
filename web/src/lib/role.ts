import { createContext, useContext } from "solid-js";

export type PanelRole = "root" | "user";

export interface RoleContextValue {
  role: () => PanelRole;
  username: () => string;
  prefix: () => string;
  href: (suffix: string) => string;
}

export const RoleContext = createContext<RoleContextValue>();

export function useRole(): RoleContextValue {
  const value = useContext(RoleContext);
  if (!value) throw new Error("r3panel role context missing");
  return value;
}

export function roleBase(role: PanelRole, username: string): string {
  return `/${role}/${encodeURIComponent(username)}`;
}
