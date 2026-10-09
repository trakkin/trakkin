import * as Api from "$/lib/api/generated/client";
import { pollTask } from "$/lib/api/polling";

export type AdapterField = Api.AdapterConfigurationFieldResponse;
export type ScalarValue = Api.ScalarValueDto;
export type Connection = Api.ConnectionResponse;
export type ConnectionDirectoryEntry = Api.ConnectionDirectoryResponse;
export type ConnectionInspection = Api.ConnectionInspectionResponse;
export type ConnectionSource = Api.ConnectionSourceResponse;
export type ConnectionDiscovery = Api.ConnectionDiscovery;

export type ReconfigureConnectionInput = Api.ReconfigureConnectionRequest;

export async function waitForDiscovery(
  connectionId: string,
  started: ConnectionDiscovery,
  signal: AbortSignal,
): Promise<ConnectionSource[]> {
  const discovery = await pollTask(
    started,
    async (id, signal) => {
      const current = await Api.getSourceDiscovery(connectionId, { signal });
      if (!current || current.id !== id) throw new Error("Source discovery was replaced. Discover sources again.");
      return current;
    },
    { signal, interval: 250, finished: (task) => task.terminal },
  );
  if (discovery.status !== "succeeded") {
    throw new Error(
      discovery.status === "cancelled"
        ? "Source discovery was cancelled."
        : (discovery.error ?? "Sources could not be discovered."),
    );
  }
  return Api.listConnectionSources(connectionId, { signal });
}
