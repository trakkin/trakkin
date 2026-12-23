import type { ChipTone } from "@trakkin/svelte";
import type { Connection, ConnectionSource } from "#/lib/api/connections.ts";
import { sentenceLabel } from "#/lib/presentation/format.ts";

export const connectionStatuses = {
  ready: { label: "Connected", tone: "success" },
  pending: { label: "Setup required", tone: "warning" },
  unavailable: { label: "Unavailable", tone: "danger" },
  disabled: { label: "Disabled", tone: "neutral" },
} satisfies Record<Connection["status"], { label: string; tone: ChipTone }>;

export function connectionSummary(connection: Connection, providerName: string | undefined, ...details: string[]) {
  const provider = providerName || connection.providerId.split(/[./]/).at(-1);
  const name = connection.displayName.trim().toLowerCase();
  return [provider, ...details].filter((part) => part && part.trim().toLowerCase() !== name).join(" \u00b7 ");
}

export function sourceSummary(source: ConnectionSource) {
  return [
    source.accountDisplayName,
    !source.included && "Not included",
    (source.included || source.availability !== "available") && sentenceLabel(source.availability),
  ]
    .filter(Boolean)
    .join(" \u00b7 ");
}
