import type { Connection, ConnectionSource } from "$/lib/api/connections";
import { listConnections } from "$/lib/api/generated/client";

export type SourceDirectoryEntry = {
  connection: Connection;
  source: ConnectionSource;
};

export type SourceDirectory = {
  sources: SourceDirectoryEntry[];
  unavailable: SourceDirectoryEntry[];
};

export async function loadSourceDirectory(signal?: AbortSignal): Promise<SourceDirectory> {
  const connections = await listConnections({ signal });
  const directory: SourceDirectory = { sources: [], unavailable: [] };
  for (const { sources, ...connection } of connections) {
    for (const source of sources) {
      if (source.availability === "removed") directory.unavailable.push({ connection, source });
      else directory.sources.push({ connection, source });
    }
  }
  return directory;
}
