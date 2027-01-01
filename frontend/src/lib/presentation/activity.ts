import ArrowDownLeft from "@lucide/svelte/icons/arrow-down-left";
import ArrowUpRight from "@lucide/svelte/icons/arrow-up-right";
import Check from "@lucide/svelte/icons/check";
import CircleAlert from "@lucide/svelte/icons/circle-alert";
import ClockArrowDown from "@lucide/svelte/icons/clock-arrow-down";
import RefreshCw from "@lucide/svelte/icons/refresh-cw";
import ScanLine from "@lucide/svelte/icons/scan-line";
import ShieldCheck from "@lucide/svelte/icons/shield-check";
import type { Activity } from "#/lib/api/generated/client.ts";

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
  if (event.kind === "run") return { icon: RefreshCw, tone: "accent" } as const;
  if (event.kind === "scan") return { icon: ScanLine, tone: "neutral" } as const;
  return { icon: ArrowUpRight, tone: "neutral" } as const;
}
