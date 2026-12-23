import {
  ArrowDownLeft,
  ArrowUpRight,
  Check,
  CircleAlert,
  GitMerge,
  ClockArrowDown,
  ScanLine,
  ShieldCheck,
} from "@lucide/svelte";
import type { ArtworkImage } from "@trakkin/svelte";
import { type Activity, getGetBinaryAssetUrl, getGetDirectoryArtworkUrl } from "#/lib/api/generated/client.ts";
import { serverHref } from "#/lib/api/paths.ts";
import { utf8Hex } from "#/lib/api/scalars.ts";

type ActivityGroup = { key: string; title: string; date: string; events: Activity[] };

export const activityFilters = [
  { value: "highlights", label: "Highlights" },
  { value: "all", label: "All activity" },
  { value: "incoming", label: "Incoming activity" },
  { value: "review", label: "Ready for review" },
  { value: "attention", label: "Needs attention" },
] as const;

export const activityIconStyle = {
  accent: "border-accent/20 bg-accent/10 text-accent",
  info: "border-info/20 bg-info/10 text-info",
  success: "border-success/20 bg-success/10 text-success",
  warning: "border-warning/20 bg-warning/10 text-warning",
  danger: "border-danger/20 bg-danger/10 text-danger",
  neutral: "border-border-subtle bg-surface-raised text-text-muted",
};

export const activityKindLabel = (kind: string) =>
  ({
    event: "History",
    change: "Library change",
    write: "Sync update",
    run: "Sync run",
    scan: "Catalog scan",
    warning: "Warning",
  })[kind] ?? "Activity";

export function activityStyle(event: Activity) {
  if (["awaiting_review", "review"].includes(event.status)) return { icon: ShieldCheck, tone: "accent" } as const;
  if (["failed", "uncertain", "blocked"].includes(event.status) || event.kind === "warning")
    return { icon: CircleAlert, tone: event.status === "failed" ? "danger" : "warning" } as const;
  if (event.status === "applied") return { icon: Check, tone: "success" } as const;
  if (event.kind === "event") return { icon: ClockArrowDown, tone: "info" } as const;
  if (event.kind === "change") return { icon: ArrowDownLeft, tone: "info" } as const;
  if (event.kind === "run") return { icon: GitMerge, tone: "accent" } as const;
  if (event.kind === "scan") return { icon: ScanLine, tone: "neutral" } as const;
  return { icon: ArrowUpRight, tone: "neutral" } as const;
}

export function activityConnectionIcon({ sourceId, connectionIcon }: Activity) {
  if (!sourceId || !connectionIcon) return;
  return serverHref(
    getGetDirectoryArtworkUrl(sourceId, "connection", utf8Hex(connectionIcon.namespace), utf8Hex(connectionIcon.value)),
  );
}

export function activityImages(event: Activity): ArtworkImage[] {
  if (!event.sourceId || !event.artworkItemKey) return [];
  const source = event.sourceId;
  const key = utf8Hex(event.artworkItemKey);
  const rank = (kind: string) =>
    ["poster", "cover"].includes(kind) ? 0 : ["thumb", "thumbnail"].includes(kind) ? 1 : 2;
  return [...(event.artwork ?? [])]
    .sort((a, b) => rank(a.kind) - rank(b.kind))
    .map((asset) => ({
      src: serverHref(getGetBinaryAssetUrl(source, key, utf8Hex(asset.namespace), utf8Hex(asset.key))),
      fit: asset.kind === "icon" ? "contain" : "cover",
    }));
}

export function activityGroups(events: Activity[]): ActivityGroup[] {
  const today = new Date();
  const yesterday = new Date(today);
  yesterday.setDate(yesterday.getDate() - 1);
  const groups = new Map<string, ActivityGroup>();
  for (const event of events) {
    const date = new Date(event.occurredAt);
    const key = date.toDateString();
    const group = groups.get(key);
    if (group) group.events.push(event);
    else
      groups.set(key, {
        key,
        title:
          key === today.toDateString()
            ? "Today"
            : key === yesterday.toDateString()
              ? "Yesterday"
              : date.toLocaleDateString(undefined, { weekday: "long" }),
        date: date.toLocaleDateString(undefined, {
          month: "short",
          day: "numeric",
          year: date.getFullYear() !== today.getFullYear() ? "numeric" : undefined,
        }),
        events: [event],
      });
  }
  return [...groups.values()];
}
