import { createSignal } from "solid-js";
import { api } from "./api";
import type { PanelRole } from "./role";
import type { Branding } from "./types";

const DEFAULT_LOGO_SVG =
  '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 502.4 502.4">' +
  '<polygon fill="#707F7D" points="125.6,467.2 0,251.2 125.6,35.2 376.8,35.2 502.4,251.2 376.8,467.2"/>' +
  '<polygon fill="#617270" points="125.6,467.2 0,251.2 219.2,180.8 376.8,35.2 502.4,251.2 350.4,427.2"/>' +
  "</svg>";

// The user-role mark keeps the operator silhouette but mirrors the inner
// facet and uses the Adminer blue-slate palette, like a sibling WHM/cPanel
// mark, so the hosting view is visually distinct from root administration.
const USER_LOGO_SVG =
  '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 502.4 502.4">' +
  '<polygon fill="#7DA4C2" points="125.6,467.2 0,251.2 125.6,35.2 376.8,35.2 502.4,251.2 376.8,467.2"/>' +
  '<polygon fill="#4F7898" points="376.8,467.2 502.4,251.2 283.2,180.8 125.6,35.2 0,251.2 152,427.2"/>' +
  "</svg>";

export const DEFAULT_BRAND_LOGO = `data:image/svg+xml,${encodeURIComponent(DEFAULT_LOGO_SVG)}`;
export const USER_BRAND_LOGO = `data:image/svg+xml,${encodeURIComponent(USER_LOGO_SVG)}`;
export const ROOT_FAVICON_PATH = "/favicon.svg";
export const USER_FAVICON_PATH = "/user-favicon.svg";

export const DEFAULT_BRANDING: Branding = {
  title: "r3panel",
  description: "rock-style control panel",
  logo: DEFAULT_BRAND_LOGO,
};

const [branding, setBranding] = createSignal<Branding>(DEFAULT_BRANDING);

export { branding };

export function brandLogoForRole(role: PanelRole | null = "root"): string {
  const logo = branding().logo;
  if (role === "user" && logo === DEFAULT_BRAND_LOGO) return USER_BRAND_LOGO;
  return logo;
}

export function applyRoleBranding(role: PanelRole | null): void {
  if (typeof document === "undefined") return;
  const root = document.documentElement;
  if (role) root.dataset.role = role;
  else delete root.dataset.role;
  const link = document.querySelector<HTMLLinkElement>('link[rel~="icon"]');
  if (!link) return;
  const usesDefaultLogo = branding().logo === DEFAULT_BRAND_LOGO;
  link.setAttribute(
    "href",
    role === "user" && usesDefaultLogo ? USER_FAVICON_PATH : ROOT_FAVICON_PATH,
  );
}

export async function loadBranding(): Promise<void> {
  try {
    const result = await api.get<Branding>("/v1/branding");
    setBranding({
      title: result.title || DEFAULT_BRANDING.title,
      description: result.description ?? DEFAULT_BRANDING.description,
      logo: result.logo || DEFAULT_BRAND_LOGO,
    });
  } catch {
    setBranding(DEFAULT_BRANDING);
  }
}
