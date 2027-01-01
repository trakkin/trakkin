<script lang="ts">
import CalendarClock from "@lucide/svelte/icons/calendar-clock";
import ChevronDown from "@lucide/svelte/icons/chevron-down";
import CircleAlert from "@lucide/svelte/icons/circle-alert";
import CircleCheck from "@lucide/svelte/icons/circle-check";
import CircleDashed from "@lucide/svelte/icons/circle-dashed";
import CircleX from "@lucide/svelte/icons/circle-x";
import Clock from "@lucide/svelte/icons/clock";
import ScanLine from "@lucide/svelte/icons/scan-line";
import { Button, Popover } from "@trakkin/svelte";
import { countLabel, formatTimestamp } from "@trakkin/svelte/format";
import type { Scan } from "#/lib/api/generated/client.ts";

type Props = {
  name: string;
  scan?: Scan;
  busy: boolean;
  disabled: boolean;
  onscan: () => void;
};

const scanStates = {
  queued: { label: "Queued", icon: Clock, color: "text-info" },
  running: { label: "Scanning", icon: CircleDashed, color: "text-info" },
  complete: { label: "Scanned", icon: CircleCheck, color: "text-success" },
  partial: { label: "Partial", icon: CircleAlert, color: "text-warning" },
  failed: { label: "Failed", icon: CircleX, color: "text-danger" },
};

let { name, scan, busy, disabled, onscan }: Props = $props();

const statusId = $props.id();
const status = $derived(
  scan?.retryAt
    ? { label: "Retry scheduled", icon: CalendarClock, color: "text-warning" }
    : scanStates[scan?.status ?? "queued"],
);
const messages = $derived(
  [
    scan?.error,
    scan?.itemCount ? `${countLabel(scan.itemCount, "item")} scanned.` : undefined,
    scan?.retryAt ? `Trakkin will scan again at ${formatTimestamp(scan.retryAt)}.` : undefined,
    scan?.status === "partial" ? "Partial scan. Trakkin kept items the provider didn't confirm as removed." : undefined,
    scan?.lastCompleteAt ? `Last complete scan: ${formatTimestamp(scan.lastCompleteAt)}` : undefined,
    scan?.historyThrough ? `Most recent history event: ${formatTimestamp(scan.historyThrough)}` : undefined,
    scan?.confirmationsPending ? "Trakkin is checking whether missing items are still in your library." : undefined,
    scan?.historyError,
    scan?.historyPending ? "There's more history to load." : undefined,
  ].filter(Boolean),
);
</script>

<div
  role="group"
  aria-label="Library scan"
  class="inline-flex shrink-0 items-center"
>
  <Button
    size="sm"
    icon={ScanLine}
    aria-label={`Scan ${name}`}
    class={scan ? "rounded-r-none hover:z-10 focus-visible:z-10" : undefined}
    loading={busy}
    {disabled}
    onclick={onscan}
  >
    <span class="max-sm:hidden">Scan</span>
  </Button>
  <span
    id={statusId}
    role="status"
    class="sr-only"
  >
    {scan ? status.label : ""}
  </span>
  {#if scan}
    <Popover.Root>
      <Popover.Trigger>
        {#snippet child({ props })}
          <Button
            {...props}
            size="sm"
            aria-label="Scan details"
            aria-describedby={statusId}
            title={status.label}
            class="-ml-px rounded-l-none data-[state=open]:bg-white/7"
          >
            <status.icon
              size={14}
              class="max-sm:hidden {status.color}"
              aria-hidden="true"
            />
            <ChevronDown
              size={12}
              aria-hidden="true"
            />
          </Button>
        {/snippet}
      </Popover.Trigger>
      <Popover.Content
        align="end"
        aria-label="Scan details"
        class="w-72 space-y-1.5 text-label wrap-anywhere text-text-secondary"
      >
        <p class="font-medium text-text-primary">{status.label}</p>
        {#each messages as text}<p>{text}</p>{/each}
      </Popover.Content>
    </Popover.Root>
  {/if}
</div>
