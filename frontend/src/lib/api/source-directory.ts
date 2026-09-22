import { listConnections, type ConnectionResponse, type ConnectionSourceResponse } from "$/lib/api/generated/client";

export type SourceDirectoryEntry = {
  connection: ConnectionResponse;
  source: ConnectionSourceResponse;
};

export async function loadSourceDirectory(signal?: AbortSignal): Promise<SourceDirectoryEntry[]> {
  const connections = await listConnections({ signal });
  return connections.flatMap((connection) => connection.sources.map((source) => ({ connection, source })));
}
