import { getItem, getItemIdentifiers, getLatestScan, type Scan } from "#/lib/api/generated/client.ts";
import { pollTask } from "#/lib/api/polling.ts";
import { utf8Hex } from "#/lib/api/scalars.ts";

export const getCatalogItem = (libraryId: string, key: string, signal?: AbortSignal) =>
  getItem(libraryId, utf8Hex(key), { signal });

export const getCatalogIdentifiers = (libraryId: string, key: string, signal?: AbortSignal) =>
  getItemIdentifiers(libraryId, utf8Hex(key), { signal });

export function activeScan(scan?: Scan | null): boolean {
  return scan?.status === "queued" || scan?.status === "running";
}

export async function waitForScan(scan: Scan, signal: AbortSignal, onprogress?: (value: Scan) => void) {
  return pollTask(
    scan,
    async () => {
      const latest = await getLatestScan(scan.libraryId, { signal });
      if (!latest || latest.id !== scan.id) throw new Error("This scan is no longer current.");
      return latest;
    },
    { interval: 700, finished: (value) => !activeScan(value), signal, onprogress },
  );
}

export function requireCompletedScan(scan: Scan) {
  if (scan.status !== "complete" && scan.status !== "partial") throw new Error(scan.error || "The scan failed.");
}
