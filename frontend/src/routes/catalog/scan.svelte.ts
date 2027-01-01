import { refreshWhileVisible } from "@trakkin/svelte/polling";
import { getAbortSignal, untrack } from "svelte";
import { activeScan, requireCompletedScan, waitForScan } from "#/lib/api/catalog.ts";
import { getErrorMessage } from "#/lib/api/client.ts";
import { getLatestScan, startScan, type Scan } from "#/lib/api/generated/client.ts";
import { latestRequest } from "#/lib/api/latest-request.ts";

type Options = {
  libraryId: () => string | undefined;
  reload: () => Promise<void>;
  report: (message: string) => void;
};

export function catalogScan({ libraryId, reload, report }: Options) {
  const request = latestRequest();
  let scan = $state<Scan>();
  let busy = $state(false);
  const id = $derived(libraryId());
  const active = $derived(scan?.libraryId === id ? scan : undefined);

  $effect(() => {
    const library = id;
    busy = false;
    scan = undefined;
    if (!library) return;
    const signal = getAbortSignal();
    let initialized = false;
    async function check(signal: AbortSignal) {
      if (busy || !library) return;
      const previous = scan;
      const latest = await getLatestScan(library, { signal });
      if (signal.aborted || busy || previous !== scan) return;
      if (latest && latest.libraryId === library) {
        scan = latest;
        if (
          initialized &&
          (latest.id !== previous?.id || activeScan(previous)) &&
          (latest.status === "complete" || latest.status === "partial")
        ) {
          await reload();
        }
      }
      initialized = true;
    }
    async function watch() {
      try {
        await check(signal);
      } catch (cause) {
        if (!signal.aborted) report(getErrorMessage(cause, "Couldn't check the scan."));
      }
      if (!signal.aborted) refreshWhileVisible(signal, () => (activeScan(scan) ? 1_500 : 15_000), check);
    }
    untrack(() => void watch());
    return request.cancel;
  });

  async function start() {
    const library = libraryId();
    if (!library || busy || activeScan(active)) return;
    const signal = request.start();
    busy = true;
    report("");
    try {
      const final = await waitForScan(await startScan(library, { signal }), signal, (value) => {
        if (!signal.aborted && library === libraryId()) scan = value;
      });
      requireCompletedScan(final);
      if (!signal.aborted) await reload();
    } catch (cause) {
      if (!signal.aborted) report(getErrorMessage(cause, "The scan failed."));
    } finally {
      if (!signal.aborted) busy = false;
    }
  }

  return {
    get active() {
      return active;
    },
    get busy() {
      return busy || activeScan(active);
    },
    start,
  };
}
