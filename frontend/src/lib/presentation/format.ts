const timestampFormatter = new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeStyle: "short" });
const instantFormatter = new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeStyle: "medium" });

export function sentenceLabel(value: string): string {
  return value.replaceAll("_", " ").replace(/^./, (letter) => letter.toUpperCase());
}

export function countLabel(count: number, noun: string, plural = `${noun}s`): string {
  return `${count.toLocaleString()} ${count === 1 ? noun : plural}`;
}

export function formatInterval(minutes: number): string {
  return minutes % 60 === 0 ? `${minutes / 60}h` : `${minutes} min`;
}

export function formatInstant(milliseconds: number): string {
  return instantFormatter.format(milliseconds);
}

export function formatTimestamp(value: string | number | null | undefined, fallback = "Not recorded"): string {
  const timestamp = typeof value === "number" ? value : value ? Date.parse(value) : NaN;
  return Number.isFinite(timestamp) ? timestampFormatter.format(timestamp) : fallback;
}
