<script lang="ts">
import type { SourceDirectory, SourceDirectoryEntry } from "$/lib/api/source-directory";
import { resolve } from "$app/paths";
import { ArrowDown, ArrowDownLeft, ArrowUp, ArrowUpRight, Library } from "@lucide/svelte";
import { Button, Checkbox, EmptyState, IconButton, Panel } from "@trakkin/svelte";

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

const zone = $props.id();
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

function move(index: number, offset: number) {
  const order = [...sourceOrder];
  order.splice(index + offset, 0, ...order.splice(index, 1));
  onreorder(order);
}
</script>

{#snippet header(label: string, reading: boolean)}
  {@const missing = reading ? sourceMissing : destinationMissing}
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
        <p class="text-meta whitespace-nowrap text-text-muted">Highest priority first</p>
      {/if}
    </div>
  </div>
{/snippet}

{#snippet library(role: "sources" | "destinations", id: string, selected: boolean, opposite: boolean)}
  {@const entry = entries.get(id)}
  {@const conflict = opposite ? `Selected in ${role === "sources" ? "Write to" : "Read from"}` : undefined}
  {@const conflictId = `${zone}-${role}-${id}-conflict`}
  <label
    class="flex min-w-0 flex-1 items-center gap-3"
    class:text-text-muted={opposite}
    title={conflict}
  >
    <Checkbox
      title={conflict ?? `${role === "sources" ? "Read from" : "Write to"} ${title(entry)}`}
      checked={selected}
      disabled={opposite || (!selected && !available.has(id))}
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
      class="sr-only">{conflict}</span
    >{/if}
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
        href={resolve("/integrations/connections")}>Manage connections</Button
      >{/snippet}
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
      {#if sourceOrder.length}
        <ul
          aria-label="Source order"
          class="divide-y divide-border-subtle px-3"
        >
          {#each sourceOrder as id, index (id)}
            {@const label = title(entries.get(id))}
            <li
              aria-label={label}
              class="flex min-w-0 items-center gap-2 px-1 py-2.5"
            >
              {@render library("sources", id, sources.includes(id), destinations.includes(id))}
              {#if reorderable}
                <div class="control-group shrink-0">
                  <IconButton
                    size="xs"
                    variant="ghost"
                    icon={ArrowUp}
                    label={`Move ${label} up`}
                    disabled={!index}
                    onclick={() => move(index, -1)}
                  />
                  <IconButton
                    size="xs"
                    variant="ghost"
                    icon={ArrowDown}
                    label={`Move ${label} down`}
                    disabled={index === sourceOrder.length - 1}
                    onclick={() => move(index, 1)}
                  />
                </div>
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
        {@const createTitle = canCreate
          ? "Create missing entries"
          : "Choose a destination that can add new entries for this data."}
        <label
          class="flex items-center gap-2.5 border-t border-border-subtle px-4 py-3 text-label"
          class:text-text-muted={!canCreate}
          title={createTitle}
        >
          <Checkbox
            title={createTitle}
            checked={createEntries}
            disabled={!canCreate}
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
