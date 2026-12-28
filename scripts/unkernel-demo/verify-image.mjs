// Verify the custom r3panel demo image boots with systemd in unkernel and
// serves the panel API through the guest nginx 8080 bridge.
import { appendFileSync, mkdirSync } from "node:fs";
import { join } from "node:path";
import {
  bundledKernelUrl,
  createKernel,
  loadKernelModule,
} from "unkernel";

const image = process.env.DEMO_IMAGE;
const outDir = process.env.VERIFY_OUT_DIR;
if (!image || !outDir) throw new Error("DEMO_IMAGE and VERIFY_OUT_DIR are required");
mkdirSync(outDir, { recursive: true });
const logFile = join(outDir, "verify.log");
const log = (s) => {
  process.stdout.write(s);
  appendFileSync(logFile, s);
};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function main() {
  log("loading kernel and booting demo image with 1 CPU / 2048 MiB / offline net\n");
  const module = await loadKernelModule(bundledKernelUrl);
  const vm = await createKernel({
    kernel: module,
    distro: image,
    cpus: 1,
    memoryMiB: 2048,
    memoryFallbackMiB: [1536, 1024],
    log: (m) => log(`[unkernel] ${m}\n`),
    onProgress: (p) => log(`[progress] ${p.stage ?? ""} ${p.loaded ?? ""}/${p.total ?? ""}\n`),
    onOutput: (b) => {
      const t = Buffer.from(b).toString();
      if (t.trim()) log(t);
    },
  });
  log(`distro info: ${JSON.stringify(vm.distro)}\n`);
  const booted = Date.now();
  let healthy = false;
  let healthText = "";
  for (let i = 0; i < 90; i++) {
    try {
      const res = await vm.fetch("http://panel.test:8080/v1/health");
      healthText = await res.text();
      if (res.ok) { healthy = true; break; }
    } catch {}
    await sleep(1000);
  }
  log(`\nhealth after ${Date.now() - booted}ms: ${healthy ? healthText : "FAILED"}\n`);
  if (healthy) {
    const blame = await vm.exec("sh", ["-c", "systemd-analyze blame --no-pager | head -25; echo ---; systemd-analyze critical-chain --no-pager | head -25"], { user: "root", timeout: 30000 }).catch((error) => ({ stdout: "", stderr: String(error) }));
    log(`--- systemd blame ---\n${blame.stdout}${blame.stderr}---\n`);
  }
  if (!healthy) {
    const rc = await vm.exec("sh", ["-c", "systemctl --failed --no-pager; journalctl -b -n 80 --no-pager"], { user: "root", timeout: 30000 }).catch((e) => ({ stdout: "", stderr: String(e) }));
    log(rc.stdout); log(rc.stderr);
    throw new Error("demo image did not become healthy");
  }
  const login = await vm.fetch("http://panel.test:8080/v1/auth/login", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ username: "siteadmin", password: "DemoPassword12345!" }),
  });
  log(`login status=${login.status}\n`);
  const cookieHeader = login.headers.get("set-cookie") ?? "";
  log(`login set-cookie present=${Boolean(cookieHeader)}\n`);
  const loginJson = await login.json();
  log(`login user=${loginJson?.user?.username} role=${loginJson?.user?.role}\n`);
  const cookie = cookieHeader.split(";")[0];
  const packages = await vm.fetch("http://panel.test:8080/v1/packages", { headers: { Cookie: cookie } });
  const packagesText = await packages.text();
  log(`packages status=${packages.status} body=${packagesText.slice(0, 250)}\n`);
  const users = await vm.fetch("http://panel.test:8080/v1/users", { headers: { Cookie: cookie } });
  const usersText = await users.text();
  log(`users status=${users.status} body=${usersText.slice(0, 250)}\n`);
  if (!packages.ok || !users.ok) throw new Error("authenticated API requests failed");
  try {
    await vm.exec("sh", ["-c", "systemctl poweroff --no-block >/dev/null 2>&1 || true"], { user: "root", timeout: 10000 });
  } catch {}
  const exit = await Promise.race([vm.exited, new Promise((r) => setTimeout(() => r({ timeout: true }), 30000))]);
  if (exit?.timeout) vm.stop?.({ reason: "verify timeout" });
  log(`\nVERIFY OK exit=${JSON.stringify(exit)}\n`);
}
main().catch((error) => {
  log(`\nVERIFY FAILED: ${error?.stack ?? error}\n`);
  process.exit(1);
});
