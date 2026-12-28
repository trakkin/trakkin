import { refreshWhileVisible } from "@trakkin/svelte/polling";
import { getAbortSignal, untrack } from "svelte";
import { activeScan, requireCompletedScan, waitForScan } from "#/lib/api/catalog.ts";
import { getErrorMessage } from "#/lib/api/client.ts";
import { latestScan, startScan, type Scan } from "#/lib/api/generated/client.ts";
import { latestRequest } from "#/lib/api/latest-request.ts";
import { sessionRequest } from "#/lib/state/session.ts";

export function catalogScan({
  sourceId,
  reload,
  report,
}: {
  sourceId: () => string | undefined;
  reload: () => Promise<void>;
  report: (message: string) => void;
}) {
  const request = latestRequest();
  let scan = $state<Scan>();
  let busy = $state(false);
  const id = $derived(sourceId());
  const active = $derived(scan?.sourceId === id ? scan : undefined);

  $effect(() => {
    const source = id;
    busy = false;
    scan = undefined;
    if (!source) return;
    const signal = AbortSignal.any([getAbortSignal(), sessionRequest().signal]);
    let initialized = false;
    async function check(signal: AbortSignal) {
      if (busy || !source) return;
      const previous = scan;
      const latest = await latestScan(source, { signal });
      if (signal.aborted || busy || previous !== scan) return;
      if (latest && latest.sourceId === source) {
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
    untrack(() => {
      void check(signal)
        .catch((error: unknown) => {
          if (!signal.aborted) report(getErrorMessage(error, "Could not read scan status"));
        })
        .finally(() => {
          if (!signal.aborted) refreshWhileVisible(signal, () => (activeScan(scan) ? 1_500 : 15_000), check);
        });
    });
    return request.cancel;
  });

  async function start() {
    const source = sourceId();
    if (!source || busy || activeScan(active)) return;
    const signal = request.start(sessionRequest().signal);
    busy = true;
    report("");
    try {
      const final = await waitForScan(await startScan(source, { signal }), signal, (value) => {
        if (!signal.aborted && source === sourceId()) scan = value;
      });
      requireCompletedScan(final);
      if (!signal.aborted) await reload();
    } catch (error) {
      if (!signal.aborted) report(getErrorMessage(error, "Catalog scan failed"));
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
