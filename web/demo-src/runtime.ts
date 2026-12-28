import { checkSupport, createKernel } from "unkernel";
import type { BootProgress, KernelHandle } from "unkernel";

export interface DemoManifest {
  version: number;
  builtAt?: string;
  image: { url: string; size: number; sha256: string };
  kernel: string;
  memoryMiB?: number;
  accounts: {
    root: { username: string; password: string };
    user: { username: string; password: string };
  };
}

class CookieJar {
  private readonly values = new Map<string, string>();

  addFrom(headers: Headers): void {
    for (const raw of readSetCookies(headers)) {
      const pair = raw.split(";", 1)[0] ?? "";
      const equals = pair.indexOf("=");
      if (equals <= 0) continue;
      const name = pair.slice(0, equals).trim();
      const value = pair.slice(equals + 1).trim();
      if (!name) continue;
      if (!value || /(?:^|;)\s*max-age=0(?:\s*;|$)/i.test(raw)) this.values.delete(name);
      else this.values.set(name, value);
    }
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
    const percent = Math.min(91, 55 + (elapsed / (timeoutMs / 1000)) * 35);
    setStage(
      ui,
      "Booting Debian 13 services…",
      `Waiting for systemd, nginx, PHP 8.4-FPM, MariaDB and r3panel (${elapsed}s)${lastError ? ` · ${lastError}` : ""}`,
      percent,
    );
    await sleep(700);
  }
  throw new Error(
    `r3panel did not become healthy inside the VM within ${Math.round(timeoutMs / 1000)} seconds. Last probe: ${lastError || "none"}`,
  );
}

async function login(vm: KernelHandle, jar: CookieJar, username: string, password: string): Promise<void> {
  const response = await vm.fetch("http://panel.test:8080/v1/auth/login", {
    method: "POST",
    headers: { "Content-Type": "application/json", Accept: "application/json" },
    body: JSON.stringify({ username, password }),
  });
  const setCookies = readSetCookies(response.headers);
  jar.addFrom(response.headers);
  console.info(
    `[r3panel-demo] login status=${response.status} setCookies=${setCookies.length} jar=${jar.header() ? "set" : "empty"} headers=${[...response.headers.keys()].join(",")}`,
  );
  if (!response.ok) {
    const text = await response.text().catch(() => "");
    throw new Error(`Demo auto-login failed (${response.status}): ${text.slice(0, 200)}`);
  }
  await response.body?.cancel().catch(() => undefined);
}

function installProxyFetch(vm: KernelHandle, jar: CookieJar): void {
  const originalFetch = window.fetch.bind(window);
  const shouldProxy = (url: URL): boolean =>
    url.origin === location.origin &&
    (url.pathname.startsWith("/v1/") ||
      url.pathname.startsWith("/files/") ||
      url.pathname.startsWith("/adminer/") ||
      url.pathname.startsWith("/api/"));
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
      const headers = new Headers(request?.headers);
      if (init?.headers) {
        new Headers(init.headers).forEach((value, key) => headers.set(key, value));
      }
      const method = (init?.method ?? request?.method ?? "GET").toUpperCase();
      let body: BodyInit | undefined = init?.body ?? undefined;
      if (body === undefined && request && method !== "GET" && method !== "HEAD") {
        body = await request.clone().arrayBuffer();
      }
      const cookie = jar.header();
      if (cookie) headers.set("Cookie", cookie);
      const trace = url.pathname === "/v1/auth/me" || url.pathname === "/v1/branding" || url.pathname.startsWith("/v1/packages");
      try {
        const response = await vm.fetch(`http://panel.test:8080${url.pathname}${url.search}`, {
          method,
          headers,
          body,
          signal: init?.signal ?? request?.signal ?? undefined,
        });
        jar.addFrom(response.headers);
        if (trace) console.info(`[r3panel-demo] proxy ${method} ${url.pathname} cookie=${cookie ? "yes" : "no"} -> ${response.status}`);
        return response;
      } catch (error) {
        console.info(`[r3panel-demo] proxy ${method} ${url.pathname} FAILED: ${error instanceof Error ? error.message : String(error)}`);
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
      const path = url.pathname;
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

function installBanner(manifest: DemoManifest): void {
  const banner = document.createElement("div");
  banner.className = "demo-banner";
  const text = document.createElement("span");
  text.innerHTML = "";
  const strong = document.createElement("strong");
  strong.textContent = "r3panel demo";
  text.append(strong, document.createTextNode(" · Debian 13 aarch64 VM in your browser · resets on reload"));
  const reload = document.createElement("button");
  reload.type = "button";
  reload.textContent = "Reload demo";
  reload.title = `Demo accounts: ${manifest.accounts.root.username} / ${manifest.accounts.user.username} · password ${manifest.accounts.root.password}`;
  reload.addEventListener("click", () => location.reload());
  banner.append(text, reload);
  document.body.append(banner);
}

export async function startDemo(): Promise<{ vm: KernelHandle; manifest: DemoManifest }> {
  const ui = loaderUi();
  try {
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
    setStage(
      ui,
      "Starting r3panel browser demo…",
      `Demo image: ${formatMiB(manifest.image.size)} · ${manifest.image.sha256.slice(0, 16)}… · memory ${manifest.memoryMiB ?? 2048} MiB`,
      5,
    );

    const vm = await createKernel({
      kernel: kernelUrl,
      distro: imageUrl,
      memoryMiB: manifest.memoryMiB ?? 2048,
      memoryFallbackMiB: [1536, 1024],
      onProgress: (progress: BootProgress) => {
        const label = kernelStageLabel(progress);
        let detail = "Preparing the Linux kernel and demo image…";
        if (progress.stage === "download" && "loaded" in progress && "total" in progress) {
          detail = `${formatMiB(progress.loaded ?? 0)} / ${formatMiB(progress.total ?? 0)} of the unkernel Linux kernel`;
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
        if (text.trim()) console.info("[guest]", text.replace(/\x1b\[[0-9;?]*[A-Za-z]/g, "").trimEnd());
      },
    });

    setStage(
      ui,
      "Booting Debian 13 aarch64…",
      "The demo image is streamed lazily over HTTP Range requests; systemd is starting nginx, PHP 8.4-FPM, MariaDB and r3panel.",
      55,
    );
    await waitForPanel(vm, ui, 180_000);

    const jar = new CookieJar();
    setStage(ui, "Signing into r3panel demo…", `Auto-login as demo root ${manifest.accounts.root.username}…`, 94);
    await login(vm, jar, manifest.accounts.root.username, manifest.accounts.root.password);
    installProxyFetch(vm, jar);
    installLinkGuard();
    installBanner(manifest);
    (window as unknown as { __R3PANEL_DEMO__?: unknown }).__R3PANEL_DEMO__ = { vm, manifest };
    setStage(ui, "Opening r3panel…", "Connected to the real panel API inside the browser VM.", 100);
    return { vm, manifest };
  } catch (error) {
    showError(ui, error);
    throw error;
  }
}
