// Browser smoke test for the GitHub Pages demo. Runs a tiny static server
// with HTTP Range support for the erofs image and drives the page in
// headless Chromium via Playwright. Runs in GitHub Actions only.
import http from "node:http";
import { createReadStream, existsSync, mkdirSync, statSync, writeFileSync, appendFileSync } from "node:fs";
import { extname, join, normalize, resolve } from "node:path";
import { chromium } from "playwright";

const externalUrl = process.env.SMOKE_URL ?? "";
const distDir = externalUrl ? "" : resolve(process.env.DIST_DIR ?? "");
const outDir = resolve(process.env.SMOKE_OUT_DIR ?? "");
const basePath = (process.env.BASE_PATH ?? "/r3panel/").replace(/\/?$/, "/");
const expectedVersion = (process.env.EXPECTED_VERSION ?? "").replace(/^v/, "");
if (!externalUrl && (!distDir || !existsSync(join(distDir, "index.html")))) {
  throw new Error("DIST_DIR must contain the built demo (or set SMOKE_URL)");
}
if (!outDir) throw new Error("SMOKE_OUT_DIR is required");
mkdirSync(outDir, { recursive: true });
const logFile = join(outDir, "browser-smoke.log");
const log = (s) => {
  process.stdout.write(s);
  appendFileSync(logFile, s);
};

const mime = {
  ".html": "text/html; charset=utf-8",
  ".js": "text/javascript; charset=utf-8",
  ".mjs": "text/javascript; charset=utf-8",
  ".css": "text/css; charset=utf-8",
  ".json": "application/json; charset=utf-8",
  ".wasm": "application/wasm",
  ".erofs": "application/octet-stream",
  ".svg": "image/svg+xml",
  ".png": "image/png",
  ".ico": "image/x-icon",
  ".txt": "text/plain; charset=utf-8",
  ".md": "text/markdown; charset=utf-8",
};

let requests = 0;
let imageBytes = 0;
const server = externalUrl ? null : http.createServer((req, res) => {
  try {
    requests += 1;
    const method = req.method ?? "GET";
    if (method !== "GET" && method !== "HEAD") {
      res.writeHead(405);
      res.end("method not allowed");
      return;
    }
    const url = new URL(req.url ?? "/", "http://127.0.0.1");
    let pathname = decodeURIComponent(url.pathname);
    if (pathname === basePath.slice(0, -1)) {
      res.writeHead(301, { Location: basePath + url.search });
      res.end();
      return;
    }
    if (!pathname.startsWith(basePath)) {
      res.writeHead(404, { "Content-Type": "text/plain" });
      res.end("not found");
      return;
    }
    let rel = pathname.slice(basePath.length);
    if (!rel || rel.endsWith("/")) rel += "index.html";
    let file = resolve(distDir, normalize(rel));
    if (!file.startsWith(distDir)) {
      res.writeHead(403);
      res.end("forbidden");
      return;
    }
    let status = 200;
    if (existsSync(file) && statSync(file).isDirectory()) file = join(file, "index.html");
    if (!existsSync(file) || !statSync(file).isFile()) {
      const fallback = join(distDir, "404.html");
      if (existsSync(fallback) && !extname(pathname)) {
        file = fallback;
        status = 404;
      } else {
        res.writeHead(404, { "Content-Type": "text/plain; charset=utf-8" });
        res.end("not found");
        return;
      }
    }
    const stat = statSync(file);
    const type = mime[extname(file).toLowerCase()] ?? "application/octet-stream";
    const range = req.headers.range;
    const headers = {
      "Content-Type": type,
      "Accept-Ranges": "bytes",
      "Cache-Control": file.endsWith(".erofs") || file.includes("/assets/") ? "public, max-age=31536000, immutable" : "no-cache",
    };
    let start = 0;
    let end = stat.size - 1;
    if (range) {
      const match = /^bytes=(\d*)-(\d*)$/.exec(range.trim());
      if (!match) {
        res.writeHead(416, { "Content-Range": `bytes */${stat.size}` });
        res.end();
        return;
      }
      start = match[1] ? Number(match[1]) : Math.max(0, stat.size - Number(match[2]));
      end = match[2] ? Math.min(stat.size - 1, Number(match[2])) : stat.size - 1;
      if (!Number.isFinite(start) || !Number.isFinite(end) || start > end || start >= stat.size) {
        res.writeHead(416, { "Content-Range": `bytes */${stat.size}` });
        res.end();
        return;
      }
      status = 206;
      headers["Content-Range"] = `bytes ${start}-${end}/${stat.size}`;
    }
    headers["Content-Length"] = String(end - start + 1);
    res.writeHead(status, headers);
    if (method === "HEAD") {
      res.end();
      return;
    }
    if (file.endsWith(".erofs")) imageBytes += end - start + 1;
    createReadStream(file, { start, end }).pipe(res);
  } catch (error) {
    res.writeHead(500);
    res.end(String(error));
  }
});

let url = externalUrl;
if (server) {
  await new Promise((resolveListen) => server.listen(0, "127.0.0.1", resolveListen));
  const addr = server.address();
  const port = typeof addr === "object" && addr ? addr.port : 0;
  url = `http://127.0.0.1:${port}${basePath}`;
  log(`static server: ${url} (dist=${distDir})\n`);
} else {
  log(`live URL: ${url}\n`);
}
if (!url.endsWith("/")) url += "/";

let browser;
let ok = false;
let consoleLines = [];
let pageErrors = [];
let consoleErrors = [];
try {
  browser = await chromium.launch({ headless: true, args: ["--no-sandbox", "--disable-dev-shm-usage"] });
  const context = await browser.newContext({ viewport: { width: 1440, height: 1050 }, deviceScaleFactor: 1 });
  const page = await context.newPage();
  page.on("pageerror", (error) => pageErrors.push(String(error?.stack ?? error)));
  page.on("console", (message) => {
    const line = `[${message.type()}] ${message.text()}`;
    consoleLines.push(line);
    if (message.type() === "error") consoleErrors.push(line);
  });
  page.on("requestfailed", (request) => consoleLines.push(`[requestfailed] ${request.url()} ${request.failure()?.errorText ?? ""}`));
  page.on("response", (response) => {
    if (response.status() >= 400) {
      const line = `[http ${response.status()}] ${response.url()}`;
      consoleLines.push(line);
      if (response.status() >= 500) consoleErrors.push(line);
    }
  });

  const started = Date.now();
  log(`navigating ${url}\n`);
  await page.goto(url, { waitUntil: "domcontentloaded", timeout: 60_000 });
  const bannerEarly = await page.locator("#browser-demo-banner").isVisible().catch(() => false);
  const loadedPromise = page.waitForSelector("main.content .page-header h1", { timeout: 300_000 });
  let maxBootPercent = 0;
  let lastBootSample = "";
  for (;;) {
    const done = await Promise.race([
      loadedPromise.then(() => true),
      page.waitForTimeout(500).then(() => false),
    ]);
    if (done) break;
    const sample = await page
      .evaluate(() => ({
        status: document.getElementById("demo-status")?.textContent || "",
        percent: document.getElementById("demo-percent")?.textContent || "",
        hidden: document.getElementById("demo-loader")?.hasAttribute("hidden") || false,
      }))
      .catch(() => null);
    if (!sample || sample.hidden) continue;
    if (sample.status.includes("Booting Debian") && sample.percent) {
      const value = Number.parseFloat(sample.percent);
      if (Number.isFinite(value)) {
        maxBootPercent = Math.max(maxBootPercent, value);
        lastBootSample = `${sample.percent} ${sample.status}`;
      }
    }
  }
  await loadedPromise;
  log(`boot progress peak=${maxBootPercent}% last=${JSON.stringify(lastBootSample)}\n`);
  const title = await page.locator("main.content .page-header h1").first().innerText();
  const dashboardUrl = new URL(page.url());
  log(`app loaded after ${Date.now() - started}ms: title=${JSON.stringify(title)} url=${dashboardUrl.pathname}\n`);
  const loaderHidden = await page.locator("#demo-loader").evaluate((el) => el.hasAttribute("hidden")).catch(() => false);
  log(`loaderHidden=${loaderHidden} bannerDuringLoad=${bannerEarly}\n`);
  const banner = page.locator("#browser-demo-banner");
  const bannerVisible = await banner.isVisible();
  const bannerText = (await banner.innerText()).replace(/\s+/g, " ").trim();
  const bannerPosition = await banner.evaluate((el) => getComputedStyle(el).position);
  const bannerBackground = await banner.evaluate((el) => getComputedStyle(el).backgroundImage);
  const bannerDismissables = await banner.locator("button, [role=button], [aria-label*='close' i]").count();
  const sourceLink = banner.locator("a.bdb-source");
  const sourceHref = await sourceLink.getAttribute("href").catch(() => null);
  const sourceText = (await sourceLink.innerText().catch(() => "")).trim();
  const sourceIcons = await sourceLink.locator("svg").count();
  log(`banner visible=${bannerVisible} position=${bannerPosition} bgImage=${bannerBackground} dismissables=${bannerDismissables} source=${JSON.stringify(sourceText)}=${sourceHref} icons=${sourceIcons} text=${JSON.stringify(bannerText)}\n`);
  const updatesCard = page.locator("section.card", { hasText: "r3panel updates" }).first();
  await updatesCard.waitFor({ state: "visible", timeout: 60_000 });
  const updatesText = (await updatesCard.innerText()).replace(/\s+/g, " ").trim();
  log(`updates card=${JSON.stringify(updatesText.slice(0, 500))}\n`);
  const updatesLower = updatesText.toLowerCase();
  if (!updatesLower.includes("current version") || !updatesLower.includes("latest version") || !updatesLower.includes("check for latest version")) {
    throw new Error(`root dashboard update card missing expected controls: ${updatesText}`);
  }
  if (expectedVersion) {
    if (!updatesText.includes(expectedVersion)) {
      throw new Error(`root dashboard update card missing current version ${expectedVersion}: ${updatesText}`);
    }
  } else if (!/\b\d+\.\d+\.\d+(?:[-+][0-9A-Za-z.-]+)?\b/.test(updatesText)) {
    throw new Error(`root dashboard update card missing current version: ${updatesText}`);
  }
  await page.screenshot({ path: join(outDir, "smoke-dashboard.png") });

  // Account switch links are plain anchors and must include the base path.
  await page.locator(".user-menu-trigger").click();
  await page.waitForSelector(".account-switch-card", { timeout: 15_000 });
  const accountHrefs = await page.locator(".account-switch-card").evaluateAll((els) =>
    els.map((el) => el.getAttribute("href") || ""),
  );
  log(`account switch hrefs=${JSON.stringify(accountHrefs)}\n`);
  await page.keyboard.press("Escape");

  // Navigate to Packages through the real header nav and verify the toggles.
  await page.locator("header .header-nav a", { hasText: "Packages" }).click();
  await page.waitForSelector(".package-card", { timeout: 60_000 });
  const packageTitle = await page.locator("main.content .page-header h1").first().innerText();
  const toggleCount = await page.locator(".package-card button[role=switch]").count();
  const bodyText = await page.locator("body").innerText();
  log(`packages title=${JSON.stringify(packageTitle)} toggles=${toggleCount} hasPhp=${bodyText.includes("PHP")} hasDemoAdmin=${bodyText.includes("Demo Admin")}\n`);
  await page.screenshot({ path: join(outDir, "smoke-packages.png") });

  // Toggle PHP off on the first package card, verify direct PATCH via guest API.
  const firstCard = page.locator(".package-card").first();
  const phpSwitch = firstCard.locator("button[role=switch][aria-label='PHP']");
  const before = await phpSwitch.getAttribute("aria-checked");
  await phpSwitch.click();
  await page.waitForSelector(".toast-success", { timeout: 60_000 });
  await page.waitForTimeout(2500);
  const after = await firstCard.locator("button[role=switch][aria-label='PHP']").getAttribute("aria-checked");
  const toast = await page.locator(".toast-success").first().innerText();
  log(`php toggle before=${before} after=${after} toast=${JSON.stringify(toast)}\n`);
  await page.screenshot({ path: join(outDir, "smoke-packages-toggled.png") });

  // Deep-link reload through 404.html fallback; this also reboots the VM from
  // the persisted data disk, so the PHP toggle must still be off.
  await page.goto(`${url}root/siteadmin/users`, { waitUntil: "domcontentloaded", timeout: 60_000 });
  await page.waitForSelector("main.content .page-header h1", { timeout: 300_000 });
  const usersTitle = await page.locator("main.content .page-header h1").first().innerText();
  const usersUrl = new URL(page.url());
  log(`deep-link users title=${JSON.stringify(usersTitle)} url=${usersUrl.pathname}\n`);
  await page.screenshot({ path: join(outDir, "smoke-users-deeplink.png") });
  await page.locator("header .header-nav a", { hasText: "Packages" }).click();
  await page.waitForSelector(".package-card", { timeout: 60_000 });
  const persistedPhp = await page.locator(".package-card").first().locator("button[role=switch][aria-label='PHP']").getAttribute("aria-checked");
  const bannerAfterReload = await page.locator("#browser-demo-banner").isVisible();
  log(`persisted php toggle after reload=${persistedPhp} bannerVisible=${bannerAfterReload}\n`);
  await page.screenshot({ path: join(outDir, "smoke-packages-persisted.png") });

  log(`image bytes requested: ${imageBytes}\n`);
  log(`consoleLines=${consoleLines.length} consoleErrors=${consoleErrors.length} pageErrors=${pageErrors.length}\n`);
  if (!loaderHidden) throw new Error("demo loader was not hidden after boot");
  if (!bannerEarly || !bannerVisible || !bannerAfterReload) throw new Error("demo banner was not persistently visible");
  if (bannerPosition !== "fixed") throw new Error(`demo banner should be fixed, got ${bannerPosition}`);
  if (bannerDismissables !== 0) throw new Error("demo banner must be non-dismissible");
  if (!bannerText.includes("r3panel browser demo")) throw new Error(`unexpected banner text: ${bannerText}`);
  if (bannerText.includes("Saved in this browser")) throw new Error("banner still shows saved state");
  if (bannerBackground !== "none") throw new Error(`banner background should be flat, got ${bannerBackground}`);
  if (sourceText !== "Source Code" || sourceIcons !== 1) throw new Error("banner source link is missing its GitHub icon/label");
  if (sourceHref !== "https://github.com/padidnet/r3panel") throw new Error(`banner source link wrong: ${sourceHref}`);
  if (maxBootPercent < 60 || maxBootPercent > 90) throw new Error(`boot progress did not ease smoothly: ${maxBootPercent}`);
  if (!dashboardUrl.pathname.startsWith(basePath) || !dashboardUrl.pathname.endsWith("/root/siteadmin/dashboard")) {
    throw new Error(`UI URL lost base path after login: ${dashboardUrl.pathname}`);
  }
  if (accountHrefs.length === 0 || accountHrefs.some((href) => !href.startsWith(basePath))) {
    throw new Error(`account switch link lost base path: ${JSON.stringify(accountHrefs)}`);
  }
  if (!accountHrefs.includes(`${basePath}user/siteadmin/account`)) {
    throw new Error(`account switch user href missing: ${JSON.stringify(accountHrefs)}`);
  }
  if (!usersUrl.pathname.startsWith(basePath)) throw new Error(`deep-link URL lost base path: ${usersUrl.pathname}`);
  if (!usersUrl.pathname.endsWith("/root/siteadmin/users")) throw new Error(`deep-link URL wrong: ${usersUrl.pathname}`);
  if (toggleCount < 6) throw new Error(`expected package switches, got ${toggleCount}`);
  if (before !== "true" || after !== "false") throw new Error(`PHP toggle did not PATCH: before=${before} after=${after}`);
  if (persistedPhp !== "false") throw new Error(`PHP toggle did not persist across reload: ${persistedPhp}`);
  if (pageErrors.length > 0) throw new Error(`page errors: ${pageErrors.join("\n")}`);
  if (usersTitle.trim().toLowerCase() !== "users") throw new Error(`deep-link reload failed: ${usersTitle}`);
  ok = true;
  log("\nBROWSER SMOKE OK\n");
} catch (error) {
  log(`\nBROWSER SMOKE FAILED: ${error?.stack ?? error}\n`);
  if (browser) {
    try {
      const pages = browser.contexts().flatMap((c) => c.pages());
      if (pages[0]) {
        await pages[0].screenshot({ path: join(outDir, "smoke-failure.png") }).catch(() => undefined);
        const text = await pages[0].locator("body").innerText().catch(() => "");
        writeFileSync(join(outDir, "failure-page.txt"), text);
      }
    } catch {}
  }
} finally {
  for (const line of consoleLines.filter((l) => l.startsWith("[error]") || l.startsWith("[warning]") || l.startsWith("[http") || l.startsWith("[requestfailed]") || l.includes("[r3panel-demo]") || l.includes("[unkernel]"))) {
    log(`${line}\n`);
  }
  for (const line of pageErrors) log(`PAGEERROR ${line}\n`);
  writeFileSync(join(outDir, "console.log"), `${consoleLines.join("\n")}\n`);
  await browser?.close().catch(() => undefined);
  if (server) await new Promise((r) => server.close(r));
}
process.exit(ok ? 0 : 1);
