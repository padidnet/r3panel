import { withBase } from "./base";
export interface DufsPathItem {
  path_type: "Dir" | "SymlinkDir" | "File" | "SymlinkFile";
  name: string;
  mtime: number;
  size: number;
}

export interface DufsIndex {
  href: string;
  kind: "Index" | "Edit" | "View";
  uri_prefix: string;
  paths?: DufsPathItem[];
  allow_upload: boolean;
  allow_delete: boolean;
  allow_search: boolean;
  allow_archive: boolean;
  auth: boolean;
  user: string | null;
  dir_exists: boolean;
  editable?: string;
}

export interface DufsSort {
  sort?: string;
  order?: string;
}

export interface DufsQuery extends DufsSort {
  q?: string;
}

export class DufsError extends Error {
  readonly status: number;

  constructor(status: number, message: string) {
    super(message);
    this.name = "DufsError";
    this.status = status;
  }
}

export const DUFS_MAX_UPLOADINGS = 1;
export const DUFS_EDITABLE_MAX_BYTES = 4 * 1024 * 1024;
export const DUFS_IFRAME_FORMATS = [
  ".pdf",
  ".jpg",
  ".jpeg",
  ".png",
  ".gif",
  ".bmp",
  ".svg",
  ".mp4",
  ".mov",
  ".avi",
  ".wmv",
  ".flv",
  ".webm",
  ".mp3",
  ".ogg",
  ".wav",
  ".m4a",
];

export function normalizePath(path: string): string {
  return path
    .split("/")
    .filter((segment) => segment.length > 0 && segment !== "." && segment !== "..")
    .join("/");
}

export function encodePath(path: string): string {
  return normalizePath(path).split("/").filter(Boolean).map(encodeURIComponent).join("/");
}

export function joinPath(parent: string, child: string): string {
  const left = normalizePath(parent);
  const right = normalizePath(child);
  if (!left) return right;
  if (!right) return left;
  return `${left}/${right}`;
}

export function splitPath(path: string): { dir: string; name: string } {
  const normalized = normalizePath(path);
  const index = normalized.lastIndexOf("/");
  if (index < 0) return { dir: "", name: normalized };
  return { dir: normalized.slice(0, index), name: normalized.slice(index + 1) };
}

export function isDirectory(entry: Pick<DufsPathItem, "path_type">): boolean {
  return entry.path_type.endsWith("Dir");
}

export function filesRootUrl(username: string): string {
  return withBase(`/files/${encodeURIComponent(username)}/`);
}

export function filesDirUrl(username: string, path: string): string {
  const encoded = encodePath(path);
  const root = filesRootUrl(username);
  return encoded ? `${root}${encoded}/` : root;
}

export function filesEntryUrl(dirUrl: string, name: string, directory: boolean): string {
  const encoded = encodePath(name);
  return `${dirUrl}${encoded}${directory ? "/" : ""}`;
}

export async function fetchDufsIndex(
  username: string,
  path: string,
  query: DufsQuery,
): Promise<DufsIndex> {
  const url = new URL(filesDirUrl(username, path), window.location.origin);
  url.searchParams.set("json", "");
  if (query.q) url.searchParams.set("q", query.q);
  if (query.sort) {
    url.searchParams.set("sort", query.sort);
    url.searchParams.set("order", query.order === "desc" ? "desc" : "asc");
  }
  const response = await fetch(url, {
    credentials: "same-origin",
    cache: "no-store",
    headers: { Accept: "application/json" },
  });
  if (!response.ok) {
    const message = (await response.text()).trim() || `${response.status} ${response.statusText}`;
    throw new DufsError(response.status, message);
  }
  return (await response.json()) as DufsIndex;
}

export async function dufsRequest(url: string, init: RequestInit = {}): Promise<void> {
  const response = await fetch(url, {
    credentials: "same-origin",
    ...init,
  });
  if (!response.ok) {
    const message = (await response.text()).trim() || `${response.status} ${response.statusText}`;
    throw new DufsError(response.status, message);
  }
}

export async function dufsHeadExists(url: string): Promise<boolean> {
  const response = await fetch(url, {
    method: "HEAD",
    credentials: "same-origin",
    cache: "no-store",
  });
  if (response.status === 200) return true;
  if (response.status === 404) return false;
  throw new DufsError(response.status, `${response.status} ${response.statusText}`);
}

export async function createDufsFolder(url: string): Promise<void> {
  await dufsRequest(url, { method: "MKCOL" });
}

export async function createDufsFile(url: string): Promise<void> {
  await dufsRequest(url, { method: "PUT", body: "" });
}

export async function deleteDufsEntry(url: string): Promise<void> {
  await dufsRequest(url, { method: "DELETE" });
}

export async function moveDufsEntry(url: string, destination: string): Promise<void> {
  await dufsRequest(url, {
    method: "MOVE",
    headers: { Destination: destination },
  });
}

export async function saveDufsFile(url: string, content: string): Promise<void> {
  await dufsRequest(url, { method: "PUT", body: content });
}

export function extName(filename: string): string {
  const dot = filename.lastIndexOf(".");
  if (dot <= 0 || dot === filename.length - 1) return "";
  return filename.slice(dot).toLowerCase();
}

export function padZero(value: number, size: number): string {
  return String(value).padStart(size, "0");
}

export function formatDufsMtime(mtime: number): string {
  if (!mtime) return "";
  const date = new Date(mtime);
  return `${date.getFullYear()}-${padZero(date.getMonth() + 1, 2)}-${padZero(date.getDate(), 2)} ${padZero(date.getHours(), 2)}:${padZero(date.getMinutes(), 2)}`;
}

export function formatDufsDirSize(size: number): string {
  const unit = size === 1 ? "item" : "items";
  const num = size >= 1000 ? `>${999}` : `${size}`;
  return `${num} ${unit}`;
}

export function formatDufsFileSize(size: number, unit?: string): [string, string] {
  const sizes = ["B", "KB", "MB", "GB", "TB"];
  const index = Math.max(
    0,
    unit ? sizes.indexOf(unit) : size > 0 ? Math.floor(Math.log(size) / Math.log(1024)) : 0,
  );
  const raw = size > 0 ? size / 1024 ** index : 0;
  if (index === 0) return [String(Math.round(raw)), "B"];
  return [raw.toFixed(1), sizes[index]];
}

export function formatDufsUploadSize(uploaded: number, total: number): string {
  const unit = formatDufsFileSize(total)[1];
  const [uploadedValue] = formatDufsFileSize(uploaded, unit);
  const [totalValue] = formatDufsFileSize(total, unit);
  return `${uploadedValue}/${totalValue} ${unit}`;
}

export function formatDufsDuration(seconds: number): string {
  if (!Number.isFinite(seconds) || seconds <= 0) return "--:--";
  const whole = Math.ceil(seconds);
  const h = Math.floor(whole / 3600);
  const m = Math.floor((whole - h * 3600) / 60);
  const s = whole - h * 3600 - m * 60;
  if (h > 0) return `${padZero(h, 2)}:${padZero(m, 2)}:${padZero(s, 2)}`;
  return `${padZero(m, 2)}:${padZero(s, 2)}`;
}

export function dufsHref(
  params: {
    path?: string;
    q?: string;
    sort?: string;
    order?: string;
    file?: string;
    mode?: "edit" | "view";
  },
  base = "/files",
): string {
  const search = new URLSearchParams();
  const path = normalizePath(params.path ?? "");
  if (path) search.set("path", path);
  if (params.q) search.set("q", params.q);
  if (params.sort) search.set("sort", params.sort);
  if (params.sort && params.order) search.set("order", params.order);
  if (params.file) {
    search.set("file", params.file);
    if (params.mode) search.set("mode", params.mode);
  }
  const query = search.toString();
  return query ? `${base}?${query}` : base;
}

export function canPreviewInFrame(filename: string): boolean {
  return DUFS_IFRAME_FORMATS.includes(extName(filename));
}

export function isImageFile(filename: string): boolean {
  return [".png", ".jpg", ".jpeg", ".gif", ".bmp", ".svg", ".webp", ".avif"].includes(
    extName(filename),
  );
}

export function isVideoFile(filename: string): boolean {
  return [".mp4", ".mov", ".avi", ".wmv", ".flv", ".webm", ".m4v", ".mkv"].includes(
    extName(filename),
  );
}

export function isAudioFile(filename: string): boolean {
  return [".mp3", ".ogg", ".wav", ".m4a", ".flac", ".aac"].includes(extName(filename));
}

export function isPdfFile(filename: string): boolean {
  return extName(filename) === ".pdf";
}

export function likelyTextBytes(bytes: Uint8Array): boolean {
  const limit = Math.min(bytes.length, 1024);
  let control = 0;
  for (let i = 0; i < limit; i += 1) {
    const byte = bytes[i];
    if (byte === 0) return false;
    if (byte < 9 || (byte > 13 && byte < 32)) control += 1;
  }
  return limit === 0 || control / limit < 0.05;
}

export function encodingFromContentType(contentType: string | null): string {
  const charset = contentType?.split(";")[1];
  if (charset && /charset/i.test(charset)) {
    const encoding = charset.split("=")[1]?.trim().toLowerCase();
    if (encoding) return encoding;
  }
  return "utf-8";
}
