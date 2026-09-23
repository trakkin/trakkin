import { latestScan, startScan } from "$/lib/api/generated/client";
import { pollTask } from "$/lib/api/polling";

export async function scanSource(source: string, signal: AbortSignal) {
  const scan = await pollTask(
    await startScan(source, { signal }),
    async (id) => {
      const latest = await latestScan(source, { signal });
      if (latest?.id !== id) throw new Error("This scan is no longer current.");
      return latest;
    },
    { interval: 700, finished: ({ status }) => status !== "queued" && status !== "running", signal },
  );
  if (scan.status !== "complete") throw new Error(scan.error || "The source scan failed.");
}
