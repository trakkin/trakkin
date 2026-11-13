const timestampFormatter = new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeStyle: "short" });
const instantFormatter = new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeStyle: "medium" });

export function sentenceLabel(value: string): string {
  return value.replaceAll("_", " ").replace(/^./, (letter) => letter.toUpperCase());
}

export function countLabel(count: number, noun: string, plural = `${noun}s`): string {
  return `${count.toLocaleString()} ${count === 1 ? noun : plural}`;
}

export function formatBytes(value?: number | null): string {
  if (value == null) return "Unavailable";
  const units = ["B", "KiB", "MiB", "GiB", "TiB", "PiB"];
  let index = 0;
  while (value >= 1024 && index < units.length - 1) {
    value /= 1024;
    index++;
  }
  return `${value.toLocaleString(undefined, { maximumFractionDigits: 1 })} ${units[index]}`;
}

export function formatInterval(minutes: number): string {
  return minutes % 60 === 0 ? `${minutes / 60}h` : `${minutes} min`;
}

export function formatUptime(seconds: number): string {
  if (seconds < 60) return "less than a minute";
  if (seconds < 3600) return `${Math.floor(seconds / 60)}m`;
  const days = Math.floor(seconds / 86400);
  return `${days ? `${days}d ` : ""}${Math.floor(seconds / 3600) % 24}h ${Math.floor(seconds / 60) % 60}m`;
}

export function formatInstant(milliseconds: number): string {
  return instantFormatter.format(milliseconds);
}

export function formatTimestamp(value: string | number | null | undefined, fallback = "Not recorded"): string {
  const timestamp = typeof value === "number" ? value : value ? Date.parse(value) : NaN;
  return Number.isFinite(timestamp) ? timestampFormatter.format(timestamp) : fallback;
}
