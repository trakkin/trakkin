import { resolve } from "$app/paths";
import * as Api from "#/lib/api/generated/client.ts";
import { pollTask } from "#/lib/api/polling.ts";
import { utf8Hex } from "#/lib/api/scalars.ts";

export type { Entry as CatalogEntry, Page as CatalogPage } from "#/lib/api/generated/client.ts";

export const itemReferences = (item: Api.Item) =>
  [...item.addresses, ...item.alternates].flatMap((address) =>
    address.kind === "reference" ? [address.reference] : [],
  );

export const itemFilter = (key: string) =>
  JSON.stringify({ match: "all", filters: [{ field: "key", op: "eq", values: [key] }] });

export function catalogHref(connectionId: string, sourceId?: string, itemKey?: string | null) {
  const params = new URLSearchParams({ connection: connectionId });
  if (sourceId) params.set("source", sourceId);
  if (itemKey) {
    params.set("scope", "descendants");
    params.set("filter", itemFilter(itemKey));
    params.set("entry", itemKey);
  }
  return resolve(`catalog?${params}`);
}

export const getCatalogItem = (source: string, key: string, signal?: AbortSignal) =>
  Api.getItem(source, utf8Hex(key), { signal });

export const getItemIdentifiers = (source: string, key: string, signal?: AbortSignal) =>
  Api.itemIdentifiers(source, utf8Hex(key), { signal });

export function activeScan(scan?: Api.Scan | null): boolean {
  return scan?.status === "queued" || scan?.status === "running";
}

export async function waitForScan(scan: Api.Scan, signal: AbortSignal, onProgress?: (value: Api.Scan) => void) {
  return pollTask(
    scan,
    async () => {
      const latest = await Api.latestScan(scan.sourceId, { signal });
      if (!latest || latest.id !== scan.id) throw new Error("This scan is no longer current.");
      return latest;
    },
    { interval: 700, finished: (value) => !activeScan(value), signal, onProgress },
  );
}

export function requireCompletedScan(scan: Api.Scan) {
  if (scan.status !== "complete" && scan.status !== "partial") throw new Error(scan.error || "The source scan failed.");
}
