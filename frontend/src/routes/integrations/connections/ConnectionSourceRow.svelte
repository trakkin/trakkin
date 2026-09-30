<script lang="ts">
import { waitForScan, requireCompletedScan } from "$/lib/api/catalog";
import { getErrorMessage } from "$/lib/api/client";
import type { ConnectionSource } from "$/lib/api/connections";
import { startScan } from "$/lib/api/generated/client";
import { sourceSummary } from "$/lib/presentation/connections";
import { sentenceLabel } from "$/lib/presentation/format";
import { ScanLine } from "@lucide/svelte";
import { Button, Notice } from "@trakkin/svelte";
import { onDestroy } from "svelte";

type Props = {
  source: ConnectionSource;
  disabled: boolean;
};

let { source, disabled }: Props = $props();
let scanning = $state(false);
let error = $state("");
const controller = new AbortController();
onDestroy(() => controller.abort());

async function scan() {
  if (scanning || source.availability !== "available") return;
  scanning = true;
  error = "";
  try {
    const signal = controller.signal;
    const result = await waitForScan(await startScan(source.id, { signal }), signal);
    requireCompletedScan(result);
  } catch (cause) {
    if (!controller.signal.aborted) error = getErrorMessage(cause, "The source scan failed");
  } finally {
    if (!controller.signal.aborted) scanning = false;
  }
}
</script>

<div class="page-gutter interactive-row grid grid-cols-[minmax(0,1fr)_auto] items-center gap-2 py-2.5">
  <div class="min-w-0">
    <p class="wrap-anywhere text-label font-medium text-text-secondary">{source.displayName}</p>
    <p class="mt-0.5 wrap-anywhere text-meta text-text-muted">
      {sentenceLabel(source.kind.name)} &middot; {sourceSummary(source)}
    </p>
  </div>
  <Button
    loading={scanning}
    icon={ScanLine}
    disabled={disabled || source.availability !== "available"}
    onclick={scan}
    size="sm"
    variant="ghost"
  >
    Scan
  </Button>
  {#if error}
    <Notice class="col-span-full">{error}</Notice>
  {/if}
</div>
