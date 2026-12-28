// Boot a demo image in the Node unkernel SDK, tracing every read from the
// read-only distro disk; used to record the boot file set and to measure how
// far into the optimized image a browser boot reads (the distro header's
// prefetch hint).
import { rmSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import {
  FileDisk,
  bundledBoot,
  bundledKernelUrl,
  createImageFromKwsparse,
  createKernel,
  loadKernelModule,
} from "unkernel";

const image = process.env.TRACE_IMAGE;
const logFile = process.env.TRACE_LOG || "";
const summaryFile = process.env.TRACE_SUMMARY;
if (!image || !summaryFile) throw new Error("TRACE_IMAGE and TRACE_SUMMARY are required");
const dataPath = process.env.TRACE_DATA || join(dirname(image), "trace-data.img");
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

const base = new FileDisk(image, { readOnly: true });
const trace = [];
const decoder = new TextDecoder();
let consoleTail = "";
let reads = 0;
let bytes = 0;
let maxEnd = 0;
const tracingDisk = {
  size: base.size,
  readOnly: true,
  flags: base.flags,
  blockSize: base.blockSize,
  read(off, views) {
    const len = views.reduce((sum, view) => sum + view.length, 0);
    reads += 1;
    bytes += len;
    if (off + len > maxEnd) maxEnd = off + len;
    if (logFile) trace.push(`${off} ${len}`);
    return base.read(off, views);
  },
  write() {
    throw new Error("trace distro is read-only");
  },
};

const module = await loadKernelModule(bundledKernelUrl);
rmSync(dataPath, { force: true });
const template = bundledBoot(module).datadisk;
if (!template) throw new Error("kernel bundle has no data disk template");
await createImageFromKwsparse(dataPath, template);
const vm = await createKernel({
  kernel: module,
  distro: tracingDisk,
  cpus: 1,
  memoryMiB: 2048,
  memoryFallbackMiB: [1536, 1024],
  disks: [{ kind: "file", path: dataPath }],
  log: () => {},
  onOutput: (bytes) => {
    consoleTail = (consoleTail + decoder.decode(bytes, { stream: true })).slice(-12000);
  },
});

const timeoutMs = Number(process.env.TRACE_TIMEOUT_MS || 180000);
const started = Date.now();
let healthy = false;
while (Date.now() - started < timeoutMs) {
  try {
    const response = await vm.fetch("http://panel.test:8080/v1/health");
    if (response.ok) {
      await response.body?.cancel().catch(() => undefined);
      healthy = true;
      break;
    }
    await response.body?.cancel().catch(() => undefined);
  } catch {
    // services still starting
  }
  await sleep(500);
}
if (!healthy) {
  console.error(`--- guest console tail ---\n${consoleTail}\n--- end guest console ---`);
  try { await vm.stop?.({ reason: "trace health timeout" }); } catch {}
  throw new Error(`trace boot did not become healthy within ${timeoutMs}ms`);
}
console.log(`trace boot healthy after ${Date.now() - started}ms`);

const login = await vm.fetch("http://panel.test:8080/v1/auth/login", {
  method: "POST",
  headers: { "Content-Type": "application/json" },
  body: JSON.stringify({ username: "siteadmin", password: "DemoPassword12345!" }),
});
const cookie = (login.headers.get("set-cookie") ?? "").split(";")[0];
await login.text();
for (const path of ["/", "/v1/auth/me", "/v1/branding", "/v1/packages", "/v1/users", "/v1/status", "/v1/metrics"]) {
  try {
    const response = await vm.fetch(`http://panel.test:8080${path}`, { headers: cookie ? { Cookie: cookie } : {} });
    await response.text();
  } catch {
    // optional panel endpoints for trace coverage
  }
}

try { await vm.stop?.({ reason: "trace complete" }); } catch {}
base.close?.();
if (logFile) writeFileSync(logFile, `${trace.join("\n")}\n`);
writeFileSync(summaryFile, `${JSON.stringify({ image, reads, bytes, maxEnd, size: base.size }, null, 2)}\n`);
console.log(`trace boot ok: reads=${reads} bytes=${bytes} maxEnd=${maxEnd}/${base.size}`);
