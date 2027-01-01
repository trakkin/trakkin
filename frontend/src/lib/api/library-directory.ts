import { listConnections, type ConnectionDirectoryEntry, type ConnectionLibrary } from "#/lib/api/generated/client.ts";

export type LibraryDirectoryEntry = {
  connection: Omit<ConnectionDirectoryEntry, "providerName" | "libraries">;
  library: ConnectionLibrary;
  providerName?: string;
};

export type LibraryDirectory = {
  libraries: LibraryDirectoryEntry[];
  unavailable: LibraryDirectoryEntry[];
  byId: Map<string, LibraryDirectoryEntry>;
};

export const emptyLibraryDirectory: LibraryDirectory = { libraries: [], unavailable: [], byId: new Map() };

export async function loadLibraryDirectory(signal?: AbortSignal): Promise<LibraryDirectory> {
  const connections = await listConnections({ signal });
  const directory: LibraryDirectory = { libraries: [], unavailable: [], byId: new Map() };
  for (const { libraries, providerName, ...connection } of connections) {
    for (const library of libraries) {
      const entry = { connection, library, providerName: providerName?.trim() || undefined };
      directory.byId.set(library.id, entry);
      if (library.included && library.availability !== "removed" && connection.status !== "disabled") {
        directory.libraries.push(entry);
      } else {
        directory.unavailable.push(entry);
      }
    }
  }
  return directory;
}
