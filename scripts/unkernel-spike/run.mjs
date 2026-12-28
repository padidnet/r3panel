// Minimal unkernel spike: boot Debian 13 aarch64, install systemd + the
// r3panel stack, seed one package/user, run the real helper, and collect logs.
// Runs in GitHub Actions only.
import { promises as dnsPromises } from "node:dns";
import { appendFileSync, mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import {
  bundledBoot,
  bundledKernelUrl,
  createImageFromKwsparse,
  createKernel,
  directBackend,
  fetchDistro,
  loadKernelModule,
  nodeFs,
} from "unkernel";

const assetsDir = process.env.ASSETS_DIR;
const spikeDir = process.env.SPIKE_DIR;
const outDir = process.env.OUT_DIR;
const dataDir = process.env.DATA_DIR;
if (!assetsDir || !spikeDir || !outDir || !dataDir) {
  throw new Error("ASSETS_DIR, SPIKE_DIR, OUT_DIR and DATA_DIR are required");
}
mkdirSync(outDir, { recursive: true });
mkdirSync(dataDir, { recursive: true });
const logFile = join(outDir, "console.log");
const reportFile = join(outDir, "report.json");
const consoleLog = (text) => {
  process.stdout.write(text);
  appendFileSync(logFile, text);
};
const hostLog = (text) => consoleLog(`[host] ${text}\n`);

const report = { steps: {}, startedAt: new Date().toISOString() };
const saveReport = () => writeFileSync(reportFile, JSON.stringify(report, null, 2) + "\n");

async function run(vm, label, file, args = [], opts = {}) {
  hostLog(`run ${label}: ${file} ${args.join(" ")}`);
  const started = Date.now();
  let result;
  try {
    result = await vm.exec(file, args, {
      user: "root",
      timeout: 120000,
      signal: AbortSignal.timeout(opts.timeoutMs ?? 900_000),
      maxBuffer: 64 * 1024 * 1024,
      ...opts,
    });
  } catch (error) {
    result = { stdout: "", stderr: `${error?.name ?? "Error"}: ${error?.message ?? error}`, exitCode: null, signal: null };
  }
  consoleLog(`\n### ${label} (exit=${result.exitCode}, signal=${result.signal}, ${Date.now() - started}ms)\n`);
  if (result.stdout) consoleLog(result.stdout.endsWith("\n") ? result.stdout : `${result.stdout}\n`);
  if (result.stderr) consoleLog(`[stderr]\n${result.stderr.endsWith("\n") ? result.stderr : `${result.stderr}\n`}`);
  report.steps[label] = {
    exitCode: result.exitCode,
    signal: result.signal,
    durationMs: Date.now() - started,
  };
  saveReport();
  return result;
}

function netBackend() {
  const direct = directBackend();
  return {
    ...direct,
    async lookup(name) {
      // Prefer the host resolver's real A records; directBackend() uses
      // dns.lookup(), which can be influenced by runner hosts entries.
      try {
        const records = await dnsPromises.resolve4(name);
        if (records.length > 0) return records;
      } catch {}
      return direct.lookup(name);
    },
  };
}

async function boot(label, { cmdline } = {}) {
  hostLog(`booting ${label}`);
  const vm = await createKernel({
    kernel: kernelModule,
    distro,
    cpus: 2,
    memoryMiB: 4096,
    net: netBackend(),
    disks: [{ kind: "file", path: dataDisk }],
    mounts: {
      "/mnt/assets": { fs: nodeFs(assetsDir), readOnly: true },
      "/mnt/spike": { fs: nodeFs(spikeDir), readOnly: true },
    },
    ...(cmdline ? { cmdline } : {}),
    log: (message) => hostLog(message),
    onProgress: (progress) => hostLog(`progress ${progress.stage ?? JSON.stringify(progress)}`),
  });
  vm.onOutput((bytes) => process.stdout.write(Buffer.from(bytes)));
  hostLog(`${label} booted; distro=${vm.distro?.label ?? "?"} stats=${JSON.stringify(vm.stats())}`);
  return vm;
}

async function poweroff(vm, label, systemd) {
  hostLog(`powering off ${label}`);
  if (systemd) {
    await run(vm, `${label}-poweroff`, "sh", ["-c", "systemctl poweroff --no-block >/dev/null 2>&1 || poweroff >/dev/null 2>&1 || true"], { timeoutMs: 30_000 });
  } else {
    await run(vm, `${label}-poweroff`, "sh", ["-c", "poweroff >/dev/null 2>&1 || true"], { timeoutMs: 30_000 });
  }
  const result = await Promise.race([
    vm.exited,
    new Promise((resolve) => setTimeout(() => resolve({ timeout: true }), 30_000)),
  ]);
  if (result?.timeout) {
    hostLog(`${label} poweroff timed out; stopping`);
    vm.stop?.({ reason: "poweroff timeout" });
  } else {
    hostLog(`${label} exited: ${JSON.stringify(result)}`);
  }
  report.steps[`${label}-exit`] = result;
  saveReport();
}

let kernelModule;
let distro;
let dataDisk;

try {
  hostLog("loading unkernel Debian 13 aarch64 image and kernel bundle");
  kernelModule = await loadKernelModule(bundledKernelUrl, { smp: true });
  const template = bundledBoot(kernelModule).datadisk;
  if (!template) throw new Error("kernel bundle has no unbundled data disk template");
  dataDisk = join(dataDir, "data.img");
  const created = await createImageFromKwsparse(dataDisk, template);
  hostLog(`created data disk ${dataDisk} size=${created.size} blocks=${created.blocks}`);
  distro = await fetchDistro("debian");
  hostLog(`Debian image: ${distro}`);

  // Boot 1 (kw-init/sysv-rc): install packages and prepare systemd PID 1.
  const vm1 = await boot("boot1");
  const b1 = await run(vm1, "boot1-script", "bash", ["/mnt/spike/boot1.sh"], { timeoutMs: 2_400_000 });
  report.steps.boot1_ok = b1.exitCode === 0;
  saveReport();
  await poweroff(vm1, "boot1", false);

  // Boot 2 (systemd PID 1): install and exercise r3panel.
  const vm2 = await boot("boot2", { cmdline: "console=hvc0 rdinit=/init systemd.unit=multi-user.target" });
  const b2 = await run(vm2, "boot2-script", "bash", ["/mnt/spike/boot2.sh"], {
    timeoutMs: 1_800_000,
    env: { GITHUB_TOKEN: process.env.GITHUB_TOKEN ?? "" },
  });
  report.steps.boot2_ok = b2.exitCode === 0;
  saveReport();
  await poweroff(vm2, "boot2", true);

  report.finishedAt = new Date().toISOString();
  report.ok = Boolean(report.steps.boot1_ok && report.steps.boot2_ok);
  saveReport();
  consoleLog(`\n[RESULT] ${JSON.stringify(report)}\n`);
  process.exit(report.ok ? 0 : 1);
} catch (error) {
  report.error = `${error?.stack ?? error}`;
  report.finishedAt = new Date().toISOString();
  report.ok = false;
  saveReport();
  consoleLog(`\n[ERROR] ${error?.stack ?? error}\n`);
  process.exit(1);
}
