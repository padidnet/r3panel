export function formatDate(value: number | null | undefined): string {
  if (value === null || value === undefined || value <= 0) return "—";
  return new Date(value * 1000).toLocaleString();
}

export function formatBytes(value: number | null | undefined): string {
  if (value === null || value === undefined) return "—";
  if (value === 0) return "0 B";
  const units = ["B", "KiB", "MiB", "GiB", "TiB"];
  const exponent = Math.min(Math.floor(Math.log(value) / Math.log(1024)), units.length - 1);
  const amount = value / 1024 ** exponent;
  return `${amount >= 10 || exponent === 0 ? amount.toFixed(0) : amount.toFixed(1)} ${units[exponent]}`;
}

export function formatMiB(usedBytes: number, limitMb: number): string {
  if (limitMb === 0) return `${formatBytes(usedBytes)} / unlimited`;
  return `${formatBytes(usedBytes)} / ${limitMb.toLocaleString()} MiB`;
}

export function formatValue(value: unknown): string {
  if (value === null || value === undefined || value === "") return "—";
  if (typeof value === "boolean") return value ? "yes" : "no";
  return String(value);
}

export function humanizeAction(action: string): string {
  return action.replaceAll(".", " › ").replaceAll("_", " ");
}

export function stateTone(state: string): "good" | "warn" | "danger" | "neutral" {
  switch (state) {
    case "running":
    case "verified":
    case "active":
    case "succeeded":
    case "completed":
      return "good";
    case "starting":
    case "stopping":
    case "pending":
    case "deleting":
    case "recorded":
      return "warn";
    case "error":
    case "failed":
    case "failing":
    case "suspended":
      return "danger";
    default:
      return "neutral";
  }
}

export function domainStatusTone(status: string): "good" | "warn" | "danger" | "neutral" {
  return stateTone(status);
}
