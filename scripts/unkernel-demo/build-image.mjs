// Build the r3panel browser-demo Debian 13 aarch64 root filesystem by
// booting the verified unkernel stack in Node, installing/seeding the demo,
// and streaming the merged root filesystem out as a tar for mkfs.erofs.
import { createWriteStream } from "node:fs";
import { appendFileSync, mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { Readable } from "node:stream";
import { finished } from "node:stream/promises";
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
const scriptsDir = process.env.DEMO_SCRIPTS_DIR;
const outDir = process.env.OUT_DIR;
const stateDir = process.env.STATE_DIR;
if (!assetsDir || !scriptsDir || !outDir || !stateDir) {
  throw new Error("ASSETS_DIR, DEMO_SCRIPTS_DIR, OUT_DIR and STATE_DIR are required");
}
mkdirSync(outDir, { recursive: true });
mkdirSync(stateDir, { recursive: true });
const logFile = join(outDir, "build.log");
const reportFile = join(outDir, "build-report.json");
const log = (text) => {
  process.stdout.write(text);
  appendFileSync(logFile, text);
};
const hostLog = (text) => log(`[host] ${text}\n`);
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
      signal: AbortSignal.timeout(opts.timeoutMs ?? 1_200_000),
      maxBuffer: 64 * 1024 * 1024,
      ...opts,
    });
  } catch (error) {
    result = { stdout: "", stderr: `${error?.name ?? "Error"}: ${error?.message ?? error}`, exitCode: null, signal: null };
  }
  log(`\n### ${label} (exit=${result.exitCode}, ${Date.now() - started}ms)\n`);
  if (result.stdout) log(result.stdout.endsWith("\n") ? result.stdout : `${result.stdout}\n`);
  if (result.stderr) log(`[stderr]\n${result.stderr.endsWith("\n") ? result.stderr : `${result.stderr}\n`}`);
  report.steps[label] = { exitCode: result.exitCode, durationMs: Date.now() - started };
  saveReport();
  if (result.exitCode !== 0) throw new Error(`${label} failed (exit=${result.exitCode})`);
  return result;
}

async function boot(label, { cmdline } = {}) {
  hostLog(`booting ${label}`);
  const vm = await createKernel({
    kernel: kernelModule,
    distro,
    cpus: 2,
    memoryMiB: 4096,
    net: directBackend(),
    disks: [{ kind: "file", path: dataDisk }],
    mounts: {
      "/mnt/assets": { fs: nodeFs(assetsDir), readOnly: true },
      "/mnt/demo-scripts": { fs: nodeFs(scriptsDir), readOnly: true },
    },
    ...(cmdline ? { cmdline } : {}),
    log: (m) => hostLog(m),
    onProgress: (p) => hostLog(`progress ${p.stage ?? ""} ${p.loaded ?? ""}/${p.total ?? ""}`),
  });
  vm.onOutput((bytes) => process.stdout.write(Buffer.from(bytes)));
  hostLog(`${label} booted stats=${JSON.stringify(vm.stats())}`);
  return vm;
}

async function poweroff(vm, label, systemd) {
  hostLog(`powering off ${label}`);
  try {
    await vm.exec("sh", ["-c", systemd ? "systemctl poweroff --no-block >/dev/null 2>&1 || true" : "poweroff >/dev/null 2>&1 || true"], { user: "root", timeout: 30000 });
  } catch {}
  const result = await Promise.race([vm.exited, new Promise((r) => setTimeout(() => r({ timeout: true }), 30000))]);
  if (result?.timeout) vm.stop?.({ reason: "poweroff timeout" });
  report.steps[`${label}-exit`] = result;
  saveReport();
  hostLog(`${label} exited ${JSON.stringify(result)}`);
}

let kernelModule;
let distro;
let dataDisk;

try {
  hostLog("loading unkernel Debian 13 aarch64 image and kernel bundle");
  kernelModule = await loadKernelModule(bundledKernelUrl, { smp: true });
  const template = bundledBoot(kernelModule).datadisk;
  if (!template) throw new Error("kernel bundle has no data disk template");
  dataDisk = join(stateDir, "data.img");
  const created = await createImageFromKwsparse(dataDisk, template);
  hostLog(`data disk ${dataDisk}: size=${created.size}`);
  distro = await fetchDistro("debian");
  hostLog(`Debian image: ${distro}`);

  const vm1 = await boot("boot1");
  await run(vm1, "boot1-script", "bash", ["/mnt/demo-scripts/boot1.sh"], { timeoutMs: 1_800_000 });
  await poweroff(vm1, "boot1", false);

  const imageId = process.env.DEMO_IMAGE_ID || `${Date.now()}`;
  const vm2 = await boot("boot2", {
    cmdline: `console=hvc0 rdinit=/init systemd.unit=multi-user.target r3panel.image=${imageId}`,
  });
  await run(vm2, "boot2-script", "bash", ["/mnt/demo-scripts/boot2.sh"], { timeoutMs: 1_200_000 });

  hostLog("exporting merged root filesystem via tar stream");
  const tarArgs = [
    "--one-file-system",
    "--numeric-owner",
    "--xattrs",
    "--xattrs-include=*",
    "--acls",
    // Keep the empty mount-point directories (base /init mounts/moves into
    // them and /run/kw-lower must exist); exclude only their live contents.
    "--exclude=./proc/*",
    "--exclude=./sys/*",
    "--exclude=./dev/*",
    "--exclude=./run/*",
    "--exclude=./tmp/*",
    "--exclude=./mnt/*",
    "--exclude=./media/*",
    "--exclude=./data/*",
    "--exclude=./lost+found/*",
    "--exclude=./kw",
    "--exclude=./usr/lib/kw",
    "--exclude=./usr/bin/kwbox",
    "--exclude=./usr/sbin/kw-overlay",
    "--exclude=./usr/local/bin/Xwayland",
    "--exclude=./usr/share/licenses/unkernel",
    "--exclude=./usr/share/licenses/unkernel.license",
    "--exclude=./var/lib/apt/lists/*",
    "--exclude=./var/cache/apt/*",
    "--exclude=./home/user",
    "--exclude=./root/.bash_history",
    "-cf",
    "-",
    "-C",
    "/",
    ".",
  ];
  const tarPath = join(outDir, "rootfs.tar");
  const tarProcess = await vm2.spawn("tar", tarArgs, { pty: false, user: "root" });
  const stderrPromise = new Response(tarProcess.stderr).text();
  const tarStarted = Date.now();
  let tarBytes = 0;
  const ws = createWriteStream(tarPath);
  const readable = Readable.fromWeb(tarProcess.stdout);
  readable.on("data", (chunk) => {
    tarBytes += chunk.length;
    if (tarBytes % (128 * 1024 * 1024) < chunk.length) hostLog(`tar streamed ${(tarBytes / 1048576).toFixed(0)} MiB`);
  });
  const pipeDone = finished(ws);
  readable.pipe(ws);
  const [ended, stderr] = await Promise.all([tarProcess.ended, stderrPromise, pipeDone]);
  hostLog(`tar ended ${JSON.stringify(ended)} bytes=${tarBytes} ms=${Date.now() - tarStarted}`);
  if (stderr) hostLog(`tar stderr: ${stderr}`);
  if (ended?.type !== "exit" || ended?.code !== 0) throw new Error(`tar failed: ${JSON.stringify(ended)}`);
  report.tar = { bytes: tarBytes, path: tarPath };
  saveReport();

  await poweroff(vm2, "boot2", true);
  report.finishedAt = new Date().toISOString();
  report.ok = true;
  saveReport();
  log(`\n[RESULT] ${JSON.stringify(report)}\n`);
} catch (error) {
  report.error = `${error?.stack ?? error}`;
  report.finishedAt = new Date().toISOString();
  report.ok = false;
  saveReport();
  log(`\n[ERROR] ${error?.stack ?? error}\n`);
  process.exit(1);
}
