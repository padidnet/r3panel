import { checkSupport, createKernel } from "unkernel";
import type { BootProgress, DiskSpec, KernelHandle } from "unkernel";

export interface DemoManifest {
  version: number;
  builtAt?: string;
  image: { url: string; size: number; sha256: string };
  kernel: string;
  kernelSize?: number;
  memoryMiB?: number;
  accounts: {
    root: { username: string; password: string };
    user: { username: string; password: string };
  };
}

const BASE_PATH = import.meta.env.BASE_URL.replace(/\/$/, "");

function stripBase(pathname: string): string {
  if (!BASE_PATH) return pathname;
  if (pathname === BASE_PATH) return "/";
  if (pathname.startsWith(`${BASE_PATH}/`)) return pathname.slice(BASE_PATH.length);
  return pathname;
}

interface DemoDiskLock {
  held: boolean;
}

/**
 * Hold the persistent demo data disk for this tab's lifetime. A second tab
 * gets a temporary in-memory snapshot instead of writing the same IndexedDB
 * disk concurrently.
 */
function acquireDemoDiskLock(): Promise<DemoDiskLock> {
  const locks = (navigator as Navigator & { locks?: LockManager }).locks;
  if (!locks?.request) return Promise.resolve({ held: true });
  return new Promise((resolve) => {
    locks
      .request("kwdisk:r3panel-demo", { ifAvailable: true }, (lock) => {
        if (!lock) {
          resolve({ held: false });
          return undefined;
        }
        return new Promise<void>(() => {
          // Keep the lock until the page closes; the promise never resolves.
          resolve({ held: true });
        });
      })
      .catch(() => resolve({ held: true }));
  });
}

class CookieJar {
  private readonly values = new Map<string, string>();

  addRaw(raw: string): void {
    const pair = raw.split(";", 1)[0] ?? "";
    const equals = pair.indexOf("=");
    if (equals <= 0) return;
    const name = pair.slice(0, equals).trim();
    const value = pair.slice(equals + 1).trim();
    if (!name) return;
    if (!value || /(?:^|;)\s*max-age=0(?:\s*;|$)/i.test(raw)) this.values.delete(name);
    else this.values.set(name, value);
  }

  addFrom(headers: Headers): void {
    for (const raw of readSetCookies(headers)) this.addRaw(raw);
  }

  header(): string {
    return [...this.values.entries()].map(([name, value]) => `${name}=${value}`).join("; ");
  }
}

function readSetCookies(headers: Headers): string[] {
  const maybe = headers as Headers & { getSetCookie?: () => string[] };
  if (typeof maybe.getSetCookie === "function") {
    try {
      const list = maybe.getSetCookie();
      if (Array.isArray(list)) return list;
    } catch {
      // fall through to get("set-cookie")
    }
  }
  const joined = headers.get("set-cookie");
  return joined ? [joined] : [];
}

interface LoaderUi {
  el: HTMLElement;
  status: HTMLElement;
  percent: HTMLElement;
  progress: HTMLElement;
  bar: HTMLElement;
  detail: HTMLElement;
  error: HTMLElement;
}

function loaderUi(): LoaderUi {
  const must = <T extends HTMLElement>(id: string): T => {
    const found = document.getElementById(id);
    if (!found) throw new Error(`demo loader element #${id} missing`);
    return found as T;
  };
  return {
    el: must("demo-loader"),
    status: must("demo-status"),
    percent: must("demo-percent"),
    progress: must("demo-progress"),
    bar: must("demo-progress-bar"),
    detail: must("demo-detail"),
    error: must("demo-error"),
  };
}

function setStage(ui: LoaderUi, status: string, detail: string, percent: number | null): void {
  ui.status.textContent = status;
  ui.detail.textContent = detail;
  if (percent === null) {
    ui.progress.classList.add("is-indeterminate");
    ui.percent.textContent = "";
  } else {
    const clamped = Math.max(0, Math.min(100, Math.round(percent)));
    ui.progress.classList.remove("is-indeterminate");
    ui.bar.style.width = `${clamped}%`;
    ui.percent.textContent = `${clamped}%`;
  }
}

function showError(ui: LoaderUi, error: unknown): void {
  const message = error instanceof Error ? error.message : String(error);
  ui.status.textContent = "Demo could not start";
  ui.detail.textContent = "The browser demo needs a recent browser with WebAssembly JSPI and WebAssembly memory.";
  ui.progress.classList.remove("is-indeterminate");
  ui.percent.textContent = "";
  ui.error.hidden = false;
  ui.error.textContent = `${message}\n\nSupported browsers: Chrome / Edge 137+, Firefox 153+, Safari 27+ (desktop).`;
}

function formatMiB(bytes: number): string {
  return `${(bytes / 1024 / 1024).toFixed(1)} MiB`;
}

function kernelStageLabel(progress: BootProgress): string {
  switch (progress.stage) {
    case "worker":
      return "Starting kernel worker…";
    case "download":
      return "Downloading Linux kernel…";
    case "compile":
      return "Compiling Linux kernel…";
    case "compiled":
      return "Kernel compiled";
    case "memory":
      return "Allocating guest memory…";
    case "instantiate":
      return "Creating Linux VM…";
    case "start":
      return "Starting Linux kernel…";
    default:
      return "Starting Linux kernel…";
  }
}

function kernelPercent(progress: BootProgress): number {
  switch (progress.stage) {
    case "worker":
      return 2;
    case "download": {
      const total = "total" in progress ? progress.total : undefined;
      const loaded = "loaded" in progress ? progress.loaded : undefined;
      if (typeof total === "number" && total > 0 && typeof loaded === "number") {
        return 5 + (loaded / total) * 25;
      }
      return 15;
    }
    case "compile":
      return 31;
    case "compiled":
      return 35;
    case "memory":
      return 40;
    case "instantiate":
      return 45;
    case "start":
      return 50;
    default:
      return 50;
  }
}

function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

async function waitForPanel(vm: KernelHandle, ui: LoaderUi, timeoutMs: number): Promise<void> {
  const started = Date.now();
  let attempts = 0;
  let exited = false;
  let lastError = "";
  let lastLogged = -10;
  void vm.exited.then((result) => {
    exited = true;
    console.info("[r3panel-demo] VM exited", JSON.stringify(result));
  });
  while (Date.now() - started < timeoutMs) {
    if (exited) throw new Error("The Linux VM exited before the r3panel API became ready.");
    attempts += 1;
    try {
      const response = await vm.fetch("http://panel.test:8080/v1/health", {
        signal: AbortSignal.timeout(8000),
      });
      if (response.ok) {
        await response.body?.cancel().catch(() => undefined);
        console.info(`[r3panel-demo] panel healthy after ${Date.now() - started} ms (${attempts} probes)`);
        return;
      }
      const text = await response.text().catch(() => "");
      lastError = `HTTP ${response.status}: ${text.slice(0, 160)}`;
    } catch (error) {
      lastError = error instanceof Error ? `${error.name}: ${error.message}` : String(error);
    }
    const elapsed = Math.round((Date.now() - started) / 1000);
    if (elapsed - lastLogged >= 5) {
      lastLogged = elapsed;
      console.info(`[r3panel-demo] waiting for panel health ${elapsed}s: ${lastError}`);
    }
    // Ease towards 90% while services come up; a typical ~8s boot lands in the
    // mid 80s instead of holding at 55% and then jumping straight to 100%.
    const bootSeconds = (Date.now() - started) / 1000;
    const percent = Math.min(90, 52 + 38 * (1 - Math.exp(-bootSeconds / 5)));
    setStage(
      ui,
      `Booting Debian 13 aarch64… (${elapsed}s)`,
      `Waiting for systemd, nginx, PHP 8.4-FPM, MariaDB and r3panel${lastError ? ` · ${lastError}` : ""}`,
      percent,
    );
    await sleep(700);
  }
  throw new Error(
    `r3panel did not become healthy inside the VM within ${Math.round(timeoutMs / 1000)} seconds. Last probe: ${lastError || "none"}`,
  );
}

interface RawHttpResponse {
  status: number;
  statusText: string;
  headers: Array<[string, string]>;
  body: Uint8Array;
}

function decodeChunkedBytes(bytes: Uint8Array): Uint8Array {
  const parts: Uint8Array[] = [];
  let index = 0;
  while (index < bytes.length) {
    let lineEnd = index;
    while (lineEnd + 1 < bytes.length && !(bytes[lineEnd] === 13 && bytes[lineEnd + 1] === 10)) lineEnd += 1;
    if (lineEnd + 1 >= bytes.length) break;
    const line = new TextDecoder().decode(bytes.subarray(index, lineEnd));
    const size = Number.parseInt(line.split(";", 1)[0]?.trim() ?? "", 16);
    if (!Number.isFinite(size) || size <= 0) break;
    const start = lineEnd + 2;
    const stop = Math.min(bytes.length, start + size);
    parts.push(bytes.subarray(start, stop));
    index = start + size + 2;
  }
  const out = new Uint8Array(parts.reduce((sum, part) => sum + part.length, 0));
  let offset = 0;
  for (const part of parts) {
    out.set(part, offset);
    offset += part.length;
  }
  return out;
}

/**
 * Raw HTTP/1.1 request over vm.connect(8080). The pinned unkernel build's
 * fetchOver() drops Set-Cookie from browser Response headers and browser
 * Headers can strip Cookie, so the demo sends API requests over the vsock
 * byte stream itself and keeps its own cookie jar.
 */
async function rawGuestRequest(
  vm: KernelHandle,
  method: string,
  path: string,
  headers: Record<string, string>,
  body: Uint8Array | null,
): Promise<RawHttpResponse> {
  const encoder = new TextEncoder();
  const lines = [`${method} ${path} HTTP/1.1`, "Host: panel.test"];
  const lower = new Set(Object.keys(headers).map((name) => name.toLowerCase()));
  if (!lower.has("accept-encoding")) lines.push("Accept-Encoding: identity");
  for (const [name, value] of Object.entries(headers)) {
    const key = name.toLowerCase();
    if (key === "host" || key === "content-length" || key === "connection" || key === "transfer-encoding") continue;
    lines.push(`${name}: ${value}`);
  }
  if (body !== null) lines.push(`Content-Length: ${body.length}`);
  else if (method === "POST" || method === "PUT" || method === "PATCH") lines.push("Content-Length: 0");
  lines.push("Connection: close", "", "");
  const head = encoder.encode(lines.join("\r\n"));
  const conn = await vm.connect(8080);
  const writer = conn.writable.getWriter();
  const payload = new Uint8Array(head.length + (body?.length ?? 0));
  payload.set(head);
  if (body) payload.set(body, head.length);
  await writer.write(payload);
  const reader = conn.readable.getReader();
  const chunks: Uint8Array[] = [];
  let total = 0;
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    if (value) {
      chunks.push(value);
      total += value.length;
    }
  }
  await writer.close().catch(() => undefined);
  const bytes = new Uint8Array(total);
  let offset = 0;
  for (const chunk of chunks) {
    bytes.set(chunk, offset);
    offset += chunk.length;
  }
  let split = -1;
  for (let i = 0; i + 3 < bytes.length; i += 1) {
    if (bytes[i] === 13 && bytes[i + 1] === 10 && bytes[i + 2] === 13 && bytes[i + 3] === 10) {
      split = i;
      break;
    }
  }
  if (split < 0) throw new Error("raw guest HTTP response has no header terminator");
  const headText = new TextDecoder().decode(bytes.subarray(0, split));
  const headerLines = headText.split("\r\n");
  const statusLine = headerLines.shift() ?? "";
  const statusMatch = /^HTTP\/1\.[01]\s+(\d{3})\s*(.*)$/.exec(statusLine);
  const status = statusMatch ? Number(statusMatch[1]) : 0;
  const statusText = statusMatch?.[2] ?? "";
  const parsedHeaders: Array<[string, string]> = [];
  for (const line of headerLines) {
    const colon = line.indexOf(":");
    if (colon <= 0) continue;
    parsedHeaders.push([line.slice(0, colon).trim().toLowerCase(), line.slice(colon + 1).trim()]);
  }
  let bodyBytes: Uint8Array = bytes.subarray(split + 4);
  const transferEncoding = parsedHeaders.find(([name]) => name === "transfer-encoding")?.[1] ?? "";
  if (transferEncoding.toLowerCase().includes("chunked")) bodyBytes = decodeChunkedBytes(bodyBytes);
  return { status, statusText, headers: parsedHeaders, body: bodyBytes };
}

function rawToResponse(raw: RawHttpResponse, includeBody = true): Response {
  const headers = new Headers();
  for (const [name, value] of raw.headers) {
    if (name === "set-cookie" || name === "content-length" || name === "connection" || name === "transfer-encoding") continue;
    headers.append(name, value);
  }
  const empty = !includeBody || raw.status === 204 || raw.status === 205 || raw.status === 304;
  return new Response(empty ? null : (raw.body as unknown as BodyInit), {
    status: raw.status,
    statusText: raw.statusText,
    headers,
  });
}

async function bodyToBytes(body: BodyInit | null | undefined): Promise<Uint8Array | null> {
  if (body === null || body === undefined) return null;
  if (typeof body === "string") return new TextEncoder().encode(body);
  if (body instanceof Uint8Array) return body;
  if (body instanceof ArrayBuffer) return new Uint8Array(body);
  if (ArrayBuffer.isView(body)) return new Uint8Array(body.buffer, body.byteOffset, body.byteLength);
  if (body instanceof Blob) return new Uint8Array(await body.arrayBuffer());
  if (body instanceof URLSearchParams) return new TextEncoder().encode(body.toString());
  return new TextEncoder().encode(String(body));
}

async function rawLogin(vm: KernelHandle, jar: CookieJar, username: string, password: string): Promise<RawHttpResponse> {
  const response = await rawGuestRequest(
    vm,
    "POST",
    "/v1/auth/login",
    { "Content-Type": "application/json", Accept: "application/json" },
    new TextEncoder().encode(JSON.stringify({ username, password })),
  );
  const cookies = response.headers.filter(([name]) => name === "set-cookie").map(([, value]) => value);
  for (const cookie of cookies) jar.addRaw(cookie);
  console.info(
    `[r3panel-demo] login status=${response.status} setCookies=${cookies.length} jar=${jar.header() ? "set" : "empty"}`,
  );
  return response;
}

async function login(vm: KernelHandle, jar: CookieJar, username: string, password: string): Promise<void> {
  const response = await rawLogin(vm, jar, username, password);
  if (response.status < 200 || response.status >= 300) {
    const text = new TextDecoder().decode(response.body);
    throw new Error(`Demo auto-login failed (${response.status}): ${text.slice(0, 200)}`);
  }
}

function installProxyFetch(vm: KernelHandle, jar: CookieJar): void {
  const originalFetch = window.fetch.bind(window);
  const shouldProxy = (url: URL): boolean => {
    const path = stripBase(url.pathname);
    return (
      url.origin === location.origin &&
      (path.startsWith("/v1/") ||
        path.startsWith("/files/") ||
        path.startsWith("/adminer/") ||
        path.startsWith("/api/"))
    );
  };
  window.fetch = (input: RequestInfo | URL, init?: RequestInit): Promise<Response> => {
    let request: Request | null = null;
    let url: URL;
    if (input instanceof Request) {
      request = input;
      url = new URL(input.url, location.href);
    } else {
      url = new URL(String(input), location.href);
    }
    if (!shouldProxy(url)) return originalFetch(input, init);
    return (async () => {
      const method = (init?.method ?? request?.method ?? "GET").toUpperCase();
      let body: BodyInit | null | undefined = init?.body ?? undefined;
      if (body === undefined && request && method !== "GET" && method !== "HEAD") {
        body = await request.clone().arrayBuffer();
      }
      const bodyBytes = method === "GET" || method === "HEAD" ? null : await bodyToBytes(body);
      const headerRecord: Record<string, string> = {};
      new Headers(request?.headers).forEach((value, key) => {
        const name = key.toLowerCase();
        if (name === "host" || name === "content-length" || name === "connection" || name === "accept-encoding") return;
        headerRecord[key] = value;
      });
      if (init?.headers) {
        new Headers(init.headers).forEach((value, key) => {
          const name = key.toLowerCase();
          if (name === "host" || name === "content-length" || name === "connection" || name === "accept-encoding") return;
          headerRecord[key] = value;
        });
      }
      const cookie = jar.header();
      if (cookie) headerRecord.Cookie = cookie;
      const routePath = stripBase(url.pathname);
      const trace = routePath === "/v1/auth/me" || routePath === "/v1/branding" || routePath.startsWith("/v1/packages");
      const mutating = method !== "GET" && method !== "HEAD" && method !== "OPTIONS";
      try {
        const raw = await rawGuestRequest(vm, method, `${routePath}${url.search}`, headerRecord, bodyBytes);
        for (const [name, value] of raw.headers) if (name === "set-cookie") jar.addRaw(value);
        if (trace) console.info(`[r3panel-demo] proxy ${method} ${routePath} cookie=${cookie ? "yes" : "no"} -> ${raw.status}`);
        if (mutating && raw.status >= 200 && raw.status < 300) {
          const flushed = await vm.sync({ timeout: 8000 });
          console.info(`[r3panel-demo] persistent disk sync after ${method} ${routePath}: ${flushed}`);
        }
        return rawToResponse(raw, method !== "HEAD");
      } catch (error) {
        console.info(`[r3panel-demo] proxy ${method} ${routePath} FAILED: ${error instanceof Error ? error.message : String(error)}`);
        throw error;
      }
    })();
  };
}

function installLinkGuard(): void {
  let noticeTimer = 0;
  const showNotice = (message: string): void => {
    document.querySelector(".demo-notice")?.remove();
    const notice = document.createElement("div");
    notice.className = "demo-notice";
    notice.textContent = message;
    document.body.append(notice);
    window.clearTimeout(noticeTimer);
    noticeTimer = window.setTimeout(() => notice.remove(), 4500);
  };
  document.addEventListener(
    "click",
    (event) => {
      const target = event.target;
      if (!(target instanceof Element)) return;
      const link = target.closest("a[href]");
      if (!(link instanceof HTMLAnchorElement)) return;
      const url = new URL(link.href, location.href);
      if (url.origin !== location.origin) return;
      const path = stripBase(url.pathname);
      if (
        path.startsWith("/files/") ||
        path.startsWith("/adminer/") ||
        path.startsWith("/v1/metrics/prometheus") ||
        path.startsWith("/add-account")
      ) {
        event.preventDefault();
        showNotice("This standalone File/Adminer/Prometheus view is not proxied in the static browser demo.");
      }
    },
    true,
  );
}

export async function startDemo(): Promise<{ vm: KernelHandle; manifest: DemoManifest }> {
  const ui = loaderUi();
  try {
    try {
      await navigator.storage?.persist?.();
    } catch {
      // Storage persistence is best-effort; the data disk still uses IndexedDB.
    }
    setStage(ui, "Checking browser…", "Checking WebAssembly JSPI support…", 1);
    const support = await checkSupport();
    if (!support.ok) throw new Error(`Unsupported browser: ${support.problems.join("; ")}`);

    const base = new URL(import.meta.env.BASE_URL, location.origin);
    setStage(ui, "Loading demo manifest…", "Fetching demo.json…", 3);
    const manifestResponse = await fetch(new URL("demo.json", base), { cache: "no-store" });
    if (!manifestResponse.ok) throw new Error(`Could not load demo.json (${manifestResponse.status}).`);
    const manifest = (await manifestResponse.json()) as DemoManifest;
    if (!manifest?.image?.url || !manifest?.kernel) throw new Error("demo.json is missing its image or kernel URL.");

    const imageUrl = new URL(manifest.image.url, base).href;
    const kernelUrl = new URL(manifest.kernel, base).href;
    const kernelSize = manifest.kernelSize ?? 0;
    setStage(
      ui,
      "Starting r3panel browser demo…",
      `Demo image: ${formatMiB(manifest.image.size)} · unkernel: ${kernelSize > 0 ? formatMiB(kernelSize) : "loading"} · memory ${manifest.memoryMiB ?? 2048} MiB`,
      5,
    );

    const diskLock = await acquireDemoDiskLock();
    if (!diskLock.held) {
      console.info("[r3panel-demo] another tab owns the persistent demo disk; this tab uses a temporary snapshot");
    }
    const disks: DiskSpec[] = [
      {
        kind: "data",
        template: "bundled",
        name: "r3panel-demo",
        mode: diskLock.held ? "persistent" : "snapshot",
      },
    ];
    const vm = await createKernel({
      kernel: kernelUrl,
      distro: imageUrl,
      disks,
      memoryMiB: manifest.memoryMiB ?? 2048,
      memoryFallbackMiB: [1536, 1024],
      onProgress: (progress: BootProgress) => {
        const label = kernelStageLabel(progress);
        let detail = "Preparing the Linux kernel and demo image…";
        if (progress.stage === "download" && "loaded" in progress && "total" in progress) {
          const loaded = progress.loaded ?? 0;
          const total = progress.total || kernelSize;
          detail = total > 0
            ? `${formatMiB(loaded)} / ${formatMiB(total)} of the unkernel Linux kernel`
            : `Downloading the unkernel Linux kernel (${formatMiB(loaded)})`;
        } else if (progress.stage === "compiled" && "ms" in progress) {
          detail = `Kernel compiled in ${progress.ms} ms`;
        } else if (progress.stage === "memory" && "mib" in progress) {
          detail = `Guest memory: ${progress.mib} MiB`;
        } else if (progress.stage === "start") {
          detail = "The Linux kernel is starting; loading systemd and services from the demo image…";
        }
        setStage(ui, label, detail, kernelPercent(progress));
      },
      log: (message: string) => console.info("[unkernel]", message),
      onOutput: (bytes: Uint8Array) => {
        const text = new TextDecoder().decode(bytes);
        if (text.trim()) console.debug("[guest]", text.replace(/\x1b\[[0-9;?]*[A-Za-z]/g, "").trimEnd());
      },
    });

    setStage(
      ui,
      "Booting Debian 13 aarch64…",
      "The demo image is streamed lazily over HTTP Range requests; systemd is starting nginx, PHP 8.4-FPM, MariaDB and r3panel.",
      52,
    );
    await waitForPanel(vm, ui, 180_000);

    const jar = new CookieJar();
    setStage(ui, "Signing into r3panel demo…", `Auto-login as demo root ${manifest.accounts.root.username}…`, 91);
    await login(vm, jar, manifest.accounts.root.username, manifest.accounts.root.password);
    installProxyFetch(vm, jar);
    installLinkGuard();
    (window as unknown as { __R3PANEL_DEMO__?: unknown }).__R3PANEL_DEMO__ = { vm, manifest };
    setStage(ui, "Opening r3panel…", "Connected to the real panel API inside the browser VM.", 97);
    return { vm, manifest };
  } catch (error) {
    showError(ui, error);
    throw error;
  }
}
