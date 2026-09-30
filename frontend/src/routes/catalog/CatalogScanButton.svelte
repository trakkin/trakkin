<script lang="ts">
import type { Scan } from "$/lib/api/generated/client";
import { ScanLine } from "@lucide/svelte";
import { Button } from "@trakkin/svelte";

type Props = {
  name: string;
  scan?: Scan;
  busy: boolean;
  disabled: boolean;
  onscan: () => void;
};

const scanStates = {
  queued: { label: "Queued", color: "text-text-muted" },
  running: { label: "Scanning", color: "text-info" },
  complete: { label: "Scanned", color: "text-success" },
  partial: { label: "Partial", color: "text-warning" },
  failed: { label: "Failed", color: "text-danger" },
};

let { name, scan, busy, disabled, onscan }: Props = $props();
const status = $derived(scanStates[scan?.status ?? "queued"]);
</script>

<div
  role="group"
  aria-label="Source scanning"
  class="control-group shrink-0"
>
  {#if scan}
    <span
      role="status"
      title={scan.error ?? undefined}
      class="control-group text-meta text-text-secondary"
    >
      <span
        aria-hidden="true"
        class={["size-1.5 shrink-0 rounded-full bg-current", status.color]}
      ></span>
      <span>{status.label}</span>
    </span>
  {/if}
  <Button
    size="sm"
    icon={ScanLine}
    aria-label={`Scan ${name}`}
    loading={busy}
    {disabled}
    onclick={onscan}
  >
    <span class={scan ? "hidden sm:inline" : undefined}>Scan</span>
  </Button>
</div>
