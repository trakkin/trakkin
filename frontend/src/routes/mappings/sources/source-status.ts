import type { ChipTone } from "@trakkin/svelte";
import type { MappingSourceResponse as MappingSource } from "#/lib/api/generated/client.ts";

type SourceStatus = {
  label: string;
  tone: ChipTone;
  pending: boolean;
};

export function sourceStatus(source: MappingSource, now = Date.now()): SourceStatus {
  if (!source.enabled) return { label: "Not in use", tone: "neutral", pending: false };
  if (source.kind === "local") return { label: "Editable source", tone: "neutral", pending: false };
  if (source.checkStartedAt) return { label: "Checking for updates", tone: "info", pending: true };
  if (source.lastError) return { label: "Update failed", tone: "danger", pending: false };
  if (source.nextCheckAt && Date.parse(source.nextCheckAt) <= now) {
    return { label: "Check scheduled", tone: "info", pending: true };
  }
  if (!source.revision) return { label: "Awaiting first update", tone: "neutral", pending: false };
  if (!source.lastSuccessfulCheckAt) return { label: "Cached mappings", tone: "neutral", pending: false };
  return { label: "Up to date", tone: "success", pending: false };
}
