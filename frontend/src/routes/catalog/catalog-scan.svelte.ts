import { requireCompletedScan, waitForScan } from "#/lib/api/catalog.ts";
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
  const active = $derived(scan?.sourceId === sourceId() ? scan : undefined);

  $effect(() => {
    const source = sourceId();
    busy = false;
    scan = undefined;
    if (!source) return;
    const signal = request.start(sessionRequest().signal);
    void latestScan(source, { signal })
      .then((latest) => {
        if (!signal.aborted && latest && latest.sourceId === source) scan = latest;
      })
      .catch((error: unknown) => {
        if (!signal.aborted) report(getErrorMessage(error, "Could not read scan status"));
      });
    return request.cancel;
  });

  async function start() {
    const source = sourceId();
    if (!source || busy) return;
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
      return busy;
    },
    start,
  };
}
