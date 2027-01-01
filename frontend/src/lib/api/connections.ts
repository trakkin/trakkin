import {
  getLatestDiscovery,
  listConnectionLibraries,
  type ConnectionDiscovery,
  type ConnectionLibrary,
} from "#/lib/api/generated/client.ts";
import { pollTask } from "#/lib/api/polling.ts";

export class DiscoveryFailure extends Error {
  constructor(readonly discovery: ConnectionDiscovery) {
    super(discovery.error ?? "Couldn't find the libraries.");
  }
}

export async function waitForDiscovery(
  connectionId: string,
  started: ConnectionDiscovery,
  signal: AbortSignal,
): Promise<ConnectionLibrary[]> {
  const discovery = await pollTask(
    started,
    async (id, signal) => {
      const current = await getLatestDiscovery(connectionId, { signal });
      if (!current || current.id !== id) throw new Error("Another check for libraries has started. Try again.");
      return current;
    },
    { signal, interval: 250, finished: (task) => task.terminal },
  );
  if (discovery.status === "cancelled") throw new Error("You cancelled the check for libraries.");
  if (discovery.status !== "succeeded") throw new DiscoveryFailure(discovery);
  return listConnectionLibraries(connectionId, { signal });
}
