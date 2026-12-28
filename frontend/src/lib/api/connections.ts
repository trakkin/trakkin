import * as Api from "#/lib/api/generated/client.ts";
import { pollTask } from "#/lib/api/polling.ts";

export type AdapterField = Api.AdapterConfigurationFieldResponse;
export type AdapterSetting = Api.AdapterSettingRequest;
export type ScalarValue = Api.ScalarValueDto;
export type AuthenticationStep = Api.AuthenticationStepResponse;
export type Connection = Api.ConnectionResponse;
export type ConnectionDirectoryEntry = Api.ConnectionDirectoryResponse;
export type ConnectionDeletionImpact = Api.ConnectionDeletionImpactResponse;
export type ConnectionInspection = Api.ConnectionInspectionResponse;
export type ConnectionSource = Api.ConnectionSourceResponse;
export type ConnectionDiscovery = Api.ConnectionDiscovery;

export type ReconfigureConnectionInput = Api.ReconfigureConnectionRequest;

export class DiscoveryFailure extends Error {
  constructor(readonly discovery: ConnectionDiscovery) {
    super(discovery.error ?? "Sources could not be discovered.");
  }
}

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
  if (discovery.status === "cancelled") throw new Error("Source discovery was cancelled.");
  if (discovery.status !== "succeeded") throw new DiscoveryFailure(discovery);
  return Api.listConnectionSources(connectionId, { signal });
}

export function retryAfterMilliseconds(step: AuthenticationStep): number {
  if (!step.retryAfter) return 1_500;
  const delay = BigInt(step.retryAfter.seconds) * 1_000n + BigInt(Math.ceil(step.retryAfter.nanoseconds / 1_000_000));
  return delay > 2_147_483_647n ? 2_147_483_647 : delay < 200n ? 200 : Number(delay);
}
