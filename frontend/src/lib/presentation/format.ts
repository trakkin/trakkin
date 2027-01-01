import { dayLabel } from "@trakkin/svelte/format";

export type DayGroup<T> = { key: string; title: string; date: string; items: T[] };

const instantFormatter = new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeStyle: "medium" });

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

export function groupByDay<T>(items: T[], time: (item: T) => number): DayGroup<T>[] {
  const year = new Date().getFullYear();
  const groups = new Map<string, DayGroup<T>>();
  for (const item of items) {
    const day = new Date(time(item));
    const key = day.toDateString();
    const group = groups.get(key);
    if (group) {
      group.items.push(item);
      continue;
    }
    const date = day.toLocaleDateString(undefined, {
      month: "short",
      day: "numeric",
      year: day.getFullYear() === year ? undefined : "numeric",
    });
    groups.set(key, { key, title: dayLabel(day), date, items: [item] });
  }
  return [...groups.values()];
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
