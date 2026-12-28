// Base path support for deployments mounted under a sub-path (for example the
// GitHub Pages demo at /r3panel/). At the root, BASE_PATH is "" and every
// helper is a no-op.
export const BASE_PATH = import.meta.env.BASE_URL.replace(/\/$/, "");

/** Prefix an app-relative URL path ("/v1/...", "/files/...") with BASE_PATH. */
export function withBase(path: string): string {
  if (!path.startsWith("/") || path.startsWith("//") || !BASE_PATH) return path;
  if (path === BASE_PATH || path.startsWith(`${BASE_PATH}/`)) return path;
  return `${BASE_PATH}${path}`;
}

/** Strip BASE_PATH from a browser location pathname to get the app route path. */
export function stripBase(pathname: string): string {
  if (!BASE_PATH) return pathname;
  if (pathname === BASE_PATH) return "/";
  if (pathname.startsWith(`${BASE_PATH}/`)) return pathname.slice(BASE_PATH.length);
  return pathname;
}
