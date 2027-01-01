import type { ChipTone } from "@trakkin/svelte";
import { countLabel, joined, sentenceLabel } from "@trakkin/svelte/format";
import type { Connection, ConnectionLibrary, Profile } from "#/lib/api/generated/client.ts";
import type { LibraryDirectoryEntry } from "#/lib/api/library-directory.ts";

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

export function libraryName(entry?: LibraryDirectoryEntry) {
  if (!entry) return "Unavailable library";
  return joined(entry.connection.displayName, entry.library.displayName);
}

export function librarySummary(library: ConnectionLibrary) {
  return joined(
    library.accountDisplayName,
    !library.included && "Not included",
    (library.included || library.availability !== "available") && sentenceLabel(library.availability),
  );
}

export function scanDescription({ scanIntervalSeconds, follow }: Profile) {
  const full =
    scanIntervalSeconds && scanIntervalSeconds !== 86_400
      ? `Full scan every ${scanInterval(scanIntervalSeconds)}.`
      : "Full scan once a day.";
  return follow ? `${full} Between scans, Trakkin ${follow}.` : full;
}

function scanInterval(seconds: number) {
  if (seconds % 3600 === 0) return countLabel(seconds / 3600, "hour");
  if (seconds % 60 === 0) return countLabel(seconds / 60, "minute");
  return countLabel(seconds, "second");
}
