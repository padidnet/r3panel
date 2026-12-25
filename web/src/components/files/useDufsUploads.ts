import { createSignal, onCleanup, onMount } from "solid-js";
import { DUFS_MAX_UPLOADINGS, encodePath, formatDufsDuration } from "../../lib/dufs";

export type UploadStatus = "queued" | "uploading" | "done" | "failed";

export interface UploadItem {
  id: number;
  name: string;
  url: string;
  status: UploadStatus;
  uploaded: number;
  total: number;
  percent: number;
  speed: number;
  eta: number;
  error: string;
}

interface UploadJob {
  id: number;
  name: string;
  url: string;
  file: File;
  offset: number;
}

interface UploadRuntime {
  startTime: number;
  lastUptime: number;
  speedRecords: number;
  speedAmounts: number[];
  speedTimes: number[];
  currentSpeed: number;
}

export interface UploadEntry {
  file: File;
  parts: string[];
}

export function useDufsUploads(onFinished: () => void | Promise<void>) {
  const [items, setItems] = createSignal<UploadItem[]>([]);
  const jobs = new Map<number, UploadJob>();
  const queue: UploadJob[] = [];
  const runtimes = new Map<number, UploadRuntime>();
  const activeXs = new Map<number, XMLHttpRequest>();
  let nextId = 1;
  let running = 0;
  let disposed = false;

  function update(id: number, patch: Partial<UploadItem>): void {
    if (disposed) return;
    setItems((current) => current.map((item) => (item.id === id ? { ...item, ...patch } : item)));
  }

  function activeUploads(): boolean {
    return items().some((item) => item.status === "queued" || item.status === "uploading");
  }

  function beforeUnload(event: BeforeUnloadEvent): void {
    if (!activeUploads()) return;
    event.preventDefault();
    event.returnValue = "";
  }

  function calcSpeed(id: number, elapsed: number, amount: number): number {
    const runtime = runtimes.get(id);
    if (!runtime) return 0;
    const records = 6;
    const next = runtime.speedRecords % records;
    let latest = next > 0 ? next - 1 : records - 1;
    if (elapsed - runtime.speedTimes[latest] < 1000) return runtime.currentSpeed;
    runtime.speedRecords += 1;
    latest = next;
    runtime.speedAmounts[latest] = amount;
    runtime.speedTimes[latest] = elapsed;
    const oldest = runtime.speedRecords < records ? 0 : (latest + 1) % records;
    const duration = runtime.speedTimes[latest] - runtime.speedTimes[oldest];
    const delta = runtime.speedAmounts[latest] - runtime.speedAmounts[oldest];
    runtime.currentSpeed = duration > 0 ? (delta / duration) * 1000 : 0;
    return runtime.currentSpeed;
  }

  function fail(id: number, error: string): void {
    update(id, { status: "failed", error, speed: 0, eta: 0 });
    running = Math.max(0, running - 1);
    activeXs.delete(id);
    void drain();
  }

  function complete(job: UploadJob): void {
    update(job.id, {
      status: "done",
      uploaded: job.file.size,
      total: job.file.size,
      percent: 100,
      speed: 0,
      eta: 0,
      error: "",
    });
    running = Math.max(0, running - 1);
    activeXs.delete(job.id);
    runtimes.delete(job.id);
    void onFinished();
    void drain();
  }

  function startXhr(job: UploadJob): void {
    const runtime: UploadRuntime = {
      startTime: Date.now(),
      lastUptime: Date.now(),
      speedRecords: 1,
      speedAmounts: [0],
      speedTimes: [0],
      currentSpeed: 0,
    };
    runtimes.set(job.id, runtime);
    update(job.id, {
      status: "uploading",
      uploaded: job.offset,
      total: job.file.size,
      percent: job.file.size ? Math.min(100, (job.offset / job.file.size) * 100) : 0,
      speed: 0,
      eta: 0,
      error: "",
    });
    const xhr = new XMLHttpRequest();
    activeXs.set(job.id, xhr);
    xhr.open(job.offset > 0 ? "PATCH" : "PUT", job.url);
    if (job.offset > 0) xhr.setRequestHeader("X-Update-Range", "append");
    xhr.upload.addEventListener("progress", (event) => {
      const now = Date.now();
      const speed = calcSpeed(job.id, now - runtime.startTime, event.loaded);
      if (now - runtime.lastUptime < 300) return;
      runtime.lastUptime = now;
      const uploaded = Math.min(job.file.size, event.loaded + job.offset);
      const percent = job.file.size ? (uploaded / job.file.size) * 100 : 100;
      const eta = speed > 0 ? (job.file.size - uploaded) / speed : 0;
      update(job.id, { uploaded, percent, speed, eta });
    });
    xhr.addEventListener("load", () => {
      if (xhr.status >= 200 && xhr.status < 300) {
        complete(job);
      } else {
        const message = xhr.responseText?.trim() || `${xhr.status} ${xhr.statusText}`;
        fail(job.id, message);
      }
    });
    xhr.addEventListener("error", () => fail(job.id, "Network error"));
    xhr.addEventListener("abort", () => {
      if (!disposed) fail(job.id, "Upload cancelled");
    });
    xhr.send(job.offset > 0 ? job.file.slice(job.offset) : job.file);
  }

  function drain(): void {
    if (disposed || running >= DUFS_MAX_UPLOADINGS) return;
    const job = queue.shift();
    if (!job) return;
    running += 1;
    startXhr(job);
  }

  function enqueue(entries: UploadEntry[], dirUrl: string): void {
    for (const entry of entries) {
      if (!entry.file.name) continue;
      const name = [...entry.parts, entry.file.name].join("/");
      const url = `${dirUrl}${encodePath(name)}`;
      const id = nextId++;
      const job: UploadJob = { id, name, url, file: entry.file, offset: 0 };
      jobs.set(id, job);
      queue.push(job);
      setItems((current) => [
        ...current,
        {
          id,
          name,
          url,
          status: "queued",
          uploaded: 0,
          total: entry.file.size,
          percent: 0,
          speed: 0,
          eta: 0,
          error: "",
        },
      ]);
    }
    drain();
  }

  async function retry(id: number): Promise<void> {
    const job = jobs.get(id);
    const item = items().find((entry) => entry.id === id);
    if (!job || !item || item.status !== "failed") return;
    try {
      const response = await fetch(job.url, {
        method: "HEAD",
        credentials: "same-origin",
        cache: "no-store",
      });
      let offset = 0;
      if (response.status === 200) {
        const value = Number(response.headers.get("content-length"));
        if (Number.isFinite(value) && value > 0 && value <= job.file.size) offset = value;
      }
      job.offset = offset;
      update(id, {
        status: "queued",
        uploaded: offset,
        percent: job.file.size ? Math.min(100, (offset / job.file.size) * 100) : 0,
        error: "",
      });
      queue.push(job);
      drain();
    } catch (failure) {
      update(id, { error: failure instanceof Error ? failure.message : "Retry failed" });
    }
  }

  function clearFinished(): void {
    setItems((current) => {
      for (const item of current) {
        if (item.status === "done") jobs.delete(item.id);
      }
      return current.filter((item) => item.status !== "done");
    });
  }

  function dismiss(id: number): void {
    const item = items().find((entry) => entry.id === id);
    if (!item || item.status === "uploading" || item.status === "queued") return;
    jobs.delete(id);
    setItems((current) => current.filter((entry) => entry.id !== id));
  }

  onMount(() => window.addEventListener("beforeunload", beforeUnload));
  onCleanup(() => {
    disposed = true;
    window.removeEventListener("beforeunload", beforeUnload);
    for (const xhr of activeXs.values()) xhr.abort();
    activeXs.clear();
  });

  return {
    items,
    enqueue,
    retry,
    clearFinished,
    dismiss,
  };
}

export function uploadDisplaySpeed(item: UploadItem): string {
  if (item.status !== "uploading" || item.speed <= 0) return "";
  if (item.speed >= 1024 * 1024) return `${(item.speed / 1024 / 1024).toFixed(1)} MB/s`;
  if (item.speed >= 1024) return `${(item.speed / 1024).toFixed(1)} KB/s`;
  return `${Math.round(item.speed)} B/s`;
}

export function uploadDisplayEta(item: UploadItem): string {
  if (item.status !== "uploading") return "";
  return formatDufsDuration(item.eta);
}
