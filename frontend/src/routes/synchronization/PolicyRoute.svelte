<script lang="ts">
import { resolve } from "$app/paths";
import ArrowDownLeft from "@lucide/svelte/icons/arrow-down-left";
import ArrowUpRight from "@lucide/svelte/icons/arrow-up-right";
import GripVertical from "@lucide/svelte/icons/grip-vertical";
import Library from "@lucide/svelte/icons/library";
import { Button, Checkbox, EmptyState, Panel } from "@trakkin/svelte";
import { tick } from "svelte";
import {
  dragHandle,
  dragHandleZone,
  SHADOW_ITEM_MARKER_PROPERTY_NAME,
  SOURCES,
  TRIGGERS,
  type DndEvent,
} from "svelte-dnd-action";
import { fromAction } from "svelte/attachments";
import type { SourceDirectory, SourceDirectoryEntry } from "#/lib/api/source-directory.ts";

type Props = {
  directory: SourceDirectory;
  sourceOrder: string[];
  destinationOrder: string[];
  sources: string[];
  destinations: string[];
  createEntries: boolean;
  canCreate: boolean;
  sourceMissing?: boolean;
  destinationMissing?: boolean;
  ontoggle: (role: "sources" | "destinations", id: string) => void;
  onreorder: (sources: string[]) => void;
};

let {
  directory,
  sourceOrder,
  destinationOrder,
  sources,
  destinations,
  createEntries = $bindable(),
  canCreate,
  sourceMissing = false,
  destinationMissing = false,
  ontoggle,
  onreorder,
}: Props = $props();

type PriorityItem = { id: string; sourceId: string; [SHADOW_ITEM_MARKER_PROPERTY_NAME]?: boolean };
const zone = $props.id();
const keyboardHelp = `${zone}-reorder-help`;
let staged = $state<PriorityItem[]>();
let drag = $state<{ original: string[]; cancelled: boolean }>();
let priority: PriorityItem[] = $derived(staged ?? sourceOrder.map((id) => ({ id, sourceId: id })));
const reorderable = $derived(sourceOrder.length > 1);
let available = $derived(new Map(directory.sources.map((entry) => [entry.source.id, entry])));
let entries = $derived(
  new Map([...directory.sources, ...directory.unavailable].map((entry) => [entry.source.id, entry])),
);
const title = (entry?: SourceDirectoryEntry) => (entry ? entry.source.displayName : "Unavailable library");
const context = (entry?: SourceDirectoryEntry) =>
  entry
    ? [entry.connection.displayName, entry.providerName].filter(Boolean).join(" \u00b7 ")
    : "This library is no longer listed in Connections.";

function consider(event: CustomEvent<DndEvent<PriorityItem>>) {
  const { items, info } = event.detail;
  if (info.trigger === TRIGGERS.DRAG_STARTED) drag = { original: [...sourceOrder], cancelled: false };
  staged = items;
  if (info.source === SOURCES.KEYBOARD && info.trigger === TRIGGERS.DRAG_STOPPED) void finish(items, info.id);
}

function finalize(event: CustomEvent<DndEvent<PriorityItem>>) {
  const { items, info } = event.detail;
  staged = items;
  if (info.source === SOURCES.POINTER) {
    if (drag && info.trigger === TRIGGERS.DROPPED_OUTSIDE_OF_ANY) drag.cancelled = true;
    void finish(items, info.id);
  }
}

async function finish(items: PriorityItem[], id: string) {
  const session = drag;
  staged = undefined;
  drag = undefined;
  if (!session) return;
  const order = items.map(({ sourceId }) => sourceId);
  if (
    !session.cancelled &&
    order.length === sourceOrder.length &&
    new Set(order).size === sourceOrder.length &&
    sourceOrder.every((source, index) => source === session.original[index] && order.includes(source)) &&
    order.some((source, index) => source !== sourceOrder[index])
  ) {
    onreorder(order);
  }
  await tick();
  document.getElementById(handleId(id))?.focus({ preventScroll: true });
}

const handleId = (id: string) => `priority-${zone}-${id}`;
</script>

{#snippet header(label: string, reading: boolean)}
  {const missing = $derived(reading ? sourceMissing : destinationMissing)}
  <div class="space-y-1 border-b border-border-subtle bg-surface-raised/45 px-4 py-3.5">
    <div class="flex items-center justify-between gap-2">
      <h3 class="flex items-center gap-2 text-label font-semibold">
        {#if reading}<ArrowDownLeft
            size={16}
            class="text-info"
            aria-hidden="true"
          />{:else}<ArrowUpRight
            size={16}
            class="text-accent"
            aria-hidden="true"
          />{/if}
        {label}
      </h3>
      {#if missing}
        <p
          id={`${zone}-${reading ? "sources" : "destinations"}-required`}
          class="text-meta text-danger"
        >
          Choose {reading ? "a source" : "a destination"}.
        </p>
      {:else if reading && reorderable}
        <p class="text-meta whitespace-nowrap text-text-muted">Drag to set priority</p>
      {/if}
      {#if reading && reorderable}
        <span
          id={keyboardHelp}
          class="sr-only"
        >
          Press Enter to pick up, then use the arrow keys. Press Enter to drop or Escape to cancel.
        </span>
      {/if}
    </div>
  </div>
{/snippet}

{#snippet library(role: "sources" | "destinations", id: string, selected: boolean, opposite: boolean)}
  {const entry = $derived(entries.get(id))}
  {const conflict = $derived(opposite ? `Selected in ${role === "sources" ? "Write to" : "Read from"}` : undefined)}
  {const conflictId = $derived(`${zone}-${role}-${id}-conflict`)}
  <label
    class={["flex min-w-0 flex-1 items-center gap-3", opposite && "text-text-muted"]}
    title={conflict}
  >
    <Checkbox
      title={conflict ?? `${role === "sources" ? "Read from" : "Write to"} ${title(entry)}`}
      checked={selected}
      disabled={!!drag || opposite || (!selected && !available.has(id))}
      aria-describedby={conflict ? conflictId : undefined}
      onCheckedChange={() => ontoggle(role, id)}
    />
    <span class="min-w-0">
      <span class="block wrap-anywhere text-label font-medium">{title(entry)}</span>
      <span class="block wrap-anywhere text-meta text-text-muted">{context(entry)}</span>
    </span>
  </label>
  {#if conflict}<span
      id={conflictId}
      class="sr-only"
    >
      {conflict}
    </span>{/if}
{/snippet}

{#if !sourceOrder.length && !destinationOrder.length}
  <EmptyState
    compact
    icon={Library}
    title="No libraries available"
    class="rounded-panel border border-border-subtle data-[invalid=true]:border-danger/60"
    aria-label="No libraries available"
    data-invalid={sourceMissing || destinationMissing}
    tabindex={sourceMissing || destinationMissing ? -1 : undefined}
  >
    {#snippet actions()}<Button
        size="sm"
        href={resolve("integrations/connections")}
      >
        Manage connections
      </Button>{/snippet}
  </EmptyState>
{:else}
  <div class="grid gap-3 sm:grid-cols-2 sm:grid-rows-[auto_1fr_auto] sm:gap-y-0">
    <Panel
      class="flex min-w-0 flex-col overflow-hidden data-[invalid=true]:border-danger/60 sm:row-span-3 sm:grid sm:grid-rows-subgrid"
      role="region"
      aria-label="Read from"
      data-invalid={sourceMissing}
      aria-describedby={sourceMissing ? `${zone}-sources-required` : undefined}
      tabindex={sourceMissing ? -1 : undefined}
    >
      {@render header("Read from", true)}
      {#if priority.length}
        <ul
          aria-label="Source order"
          class="divide-y divide-border-subtle px-3"
          {@attach fromAction(dragHandleZone, () => ({
            items: priority,
            type: zone,
            dragDisabled: !reorderable,
            dropFromOthersDisabled: true,
            dropTargetStyle: {},
            flipDurationMs: 0,
            dropAnimationDisabled: true,
            delayTouchStart: true,
          }))}
          onconsider={consider}
          onfinalize={finalize}
          onkeydowncapture={(event) => {
            if (drag && event.key === "Escape") drag.cancelled = true;
          }}
        >
          {#each priority as item (item.id)}
            {const label = $derived(title(entries.get(item.sourceId)))}
            <li
              aria-label={label}
              data-is-dnd-shadow-item-hint={item[SHADOW_ITEM_MARKER_PROPERTY_NAME] || undefined}
              class="flex min-w-0 items-center gap-2 px-1 py-2.5"
            >
              {@render library(
                "sources",
                item.sourceId,
                sources.includes(item.sourceId),
                destinations.includes(item.sourceId),
              )}
              {#if reorderable}
                <span
                  {@attach fromAction(dragHandle)}
                  role="button"
                  tabindex={0}
                  id={handleId(item.id)}
                  aria-label={`Reorder ${label}`}
                  aria-describedby={keyboardHelp}
                  title={`Reorder ${label}`}
                  class="flex size-7 shrink-0 touch-none items-center justify-center rounded-control text-text-muted outline-none hover:bg-white/4 hover:text-text-primary focus-visible:ring-2 focus-visible:ring-accent/20"
                >
                  <GripVertical
                    size={16}
                    aria-hidden="true"
                  />
                </span>
              {/if}
            </li>
          {/each}
        </ul>
      {:else}
        <p class="px-4 py-4 text-meta text-text-muted">No source libraries available</p>
      {/if}
      <div
        class="hidden border-t border-border-subtle sm:block"
        aria-hidden="true"
      ></div>
    </Panel>
    <Panel
      class="flex min-w-0 flex-col overflow-hidden data-[invalid=true]:border-danger/60 sm:row-span-3 sm:grid sm:grid-rows-subgrid"
      role="region"
      aria-label="Write to"
      data-invalid={destinationMissing}
      aria-describedby={destinationMissing ? `${zone}-destinations-required` : undefined}
      tabindex={destinationMissing ? -1 : undefined}
    >
      {@render header("Write to", false)}
      {#if destinationOrder.length}
        <ul
          aria-label="Destination libraries"
          class="divide-y divide-border-subtle px-3"
        >
          {#each destinationOrder as id (id)}
            <li class="flex min-w-0 items-center gap-2 px-1 py-2.5">
              {@render library("destinations", id, destinations.includes(id), sources.includes(id))}
            </li>
          {/each}
        </ul>
        {const createTitle = $derived(
          canCreate ? "Create missing entries" : "Choose a destination that can add new entries for this data.",
        )}
        <label
          class={[
            "flex items-center gap-2.5 border-t border-border-subtle px-4 py-3 text-label",
            !canCreate && "text-text-muted",
          ]}
          title={createTitle}
        >
          <Checkbox
            title={createTitle}
            checked={createEntries}
            disabled={!canCreate || !!drag}
            onCheckedChange={(checked) => (createEntries = checked)}
          />
          Create missing entries
        </label>
      {:else}
        <p class="px-4 py-4 text-meta text-text-muted">No destination libraries available</p>
      {/if}
    </Panel>
  </div>
{/if}
