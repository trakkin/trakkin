<script lang="ts">
import ChevronDown from "@lucide/svelte/icons/chevron-down";
import ScanLine from "@lucide/svelte/icons/scan-line";
import { Button } from "@trakkin/svelte";
import { countLabel } from "@trakkin/svelte/format";
import { Popover } from "bits-ui";
import type { Scan } from "#/lib/api/generated/client.ts";
import { formatInstant } from "#/lib/presentation/format.ts";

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

const status = $derived(
  scan?.retryAt ? { label: "Retry scheduled", color: "text-warning" } : scanStates[scan?.status ?? "queued"],
);
const messages = $derived(
  [
    scan?.error,
    scan?.itemCount ? `${countLabel(scan.itemCount, "item")} scanned.` : undefined,
    scan?.retryAt ? `Trakkin will scan again at ${formatInstant(scan.retryAt)}.` : undefined,
    scan?.status === "partial" ? "Partial scan. Trakkin kept items the provider didn't confirm as removed." : undefined,
    scan?.lastCompleteAt ? `Last complete scan: ${formatInstant(scan.lastCompleteAt)}` : undefined,
    scan?.historyThrough ? `Most recent history event: ${formatInstant(scan.historyThrough)}` : undefined,
    scan?.confirmationsPending ? "Trakkin is checking whether missing items are still in your library." : undefined,
    scan?.historyError,
    scan?.historyPending ? "There's more history to load." : undefined,
  ].filter(Boolean),
);
</script>

{#snippet progress()}
  <span
    aria-hidden="true"
    class={["size-1.5 shrink-0 rounded-full bg-current", status.color]}
  ></span>
  <span>{status.label}</span>
{/snippet}

<div
  role="group"
  aria-label="Source scanning"
  class="control-group shrink-0"
>
  {#if scan}
    <section
      aria-label="Source scan status"
      aria-live="polite"
    >
      {#if messages.length}
        <Popover.Root>
          <Popover.Trigger
            aria-label="Scan details"
            title="Scan details"
            class="control-group control-size cursor-pointer rounded-control text-meta text-text-secondary hover:bg-white/5 sm:px-1.5"
            data-size="sm"
          >
            {@render progress()}<ChevronDown
              size={12}
              aria-hidden="true"
            />
          </Popover.Trigger>
          <Popover.Portal>
            <Popover.Content
              align="end"
              sideOffset={6}
              collisionPadding={8}
              class="z-50 max-h-(--bits-popover-content-available-height) w-72 max-w-[calc(100vw-1rem)] space-y-1.5 overflow-y-auto rounded-panel border border-border-strong bg-surface-overlay p-3 text-label wrap-anywhere text-text-secondary shadow-xl outline-none"
            >
              {#each messages as text}<p>{text}</p>{/each}
            </Popover.Content>
          </Popover.Portal>
        </Popover.Root>
      {:else}
        <span
          role="status"
          class="control-group text-meta text-text-secondary"
        >
          {@render progress()}
        </span>
      {/if}
    </section>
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
