import type { ChipTone } from "@trakkin/svelte";
import { joined, sentenceLabel } from "@trakkin/svelte/format";
import type { Connection, ConnectionSource } from "#/lib/api/connections.ts";
import type { SourceDirectoryEntry } from "#/lib/api/source-directory.ts";

export const connectionStatuses = {
  ready: { label: "Connected", tone: "success" },
  pending: { label: "Setup required", tone: "warning" },
  unavailable: { label: "Unavailable", tone: "danger" },
  disabled: { label: "Disabled", tone: "neutral" },
} satisfies Record<Connection["status"], { label: string; tone: ChipTone }>;

export function connectionSummary(connection: Connection, providerName: string | undefined, ...details: string[]) {
  const provider = providerName || connection.providerId.split(/[./]/).at(-1);
  const name = connection.displayName.trim().toLowerCase();
  return joined(...[provider, ...details].filter((part) => part?.trim().toLowerCase() !== name));
}

export function libraryName(library?: SourceDirectoryEntry) {
  if (!library) return "Unavailable library";
  return joined(library.connection.displayName, library.source.displayName);
}

export function sourceSummary(source: ConnectionSource) {
  return joined(
    source.accountDisplayName,
    !source.included && "Not included",
    (source.included || source.availability !== "available") && sentenceLabel(source.availability),
  );
}
