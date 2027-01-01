import type { ConnectionDirectoryEntry, ConnectionSource } from "#/lib/api/connections.ts";
import { listConnections } from "#/lib/api/generated/client.ts";

export type SourceDirectoryEntry = {
  connection: Omit<ConnectionDirectoryEntry, "providerName" | "sources">;
  source: ConnectionSource;
  providerName?: string;
};

export type SourceDirectory = {
  sources: SourceDirectoryEntry[];
  unavailable: SourceDirectoryEntry[];
  byId: Map<string, SourceDirectoryEntry>;
};

export const emptySourceDirectory: SourceDirectory = { sources: [], unavailable: [], byId: new Map() };

export async function loadSourceDirectory(signal?: AbortSignal): Promise<SourceDirectory> {
  const connections = await listConnections({ signal });
  const directory: SourceDirectory = { sources: [], unavailable: [], byId: new Map() };
  for (const { sources, providerName, ...connection } of connections) {
    for (const source of sources) {
      const entry = { connection, source, providerName: providerName?.trim() || undefined };
      directory.byId.set(source.id, entry);
      if (source.included && source.availability !== "removed" && connection.status !== "disabled") {
        directory.sources.push(entry);
      } else {
        directory.unavailable.push(entry);
      }
    }
  }
  return directory;
}
