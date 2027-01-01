<script lang="ts">
import { resolve } from "$app/paths";
import ArrowDownLeft from "@lucide/svelte/icons/arrow-down-left";
import ArrowUpRight from "@lucide/svelte/icons/arrow-up-right";
import GripVertical from "@lucide/svelte/icons/grip-vertical";
import Library from "@lucide/svelte/icons/library";
import { Button, Checkbox, CheckboxField, EmptyState, MediaArtwork, Panel } from "@trakkin/svelte";
import { joined } from "@trakkin/svelte/format";
import { dragHandle, SHADOW_ITEM_MARKER_PROPERTY_NAME } from "svelte-dnd-action";
import { fromAction } from "svelte/attachments";
import type { LibraryDirectory, LibraryDirectoryEntry } from "#/lib/api/library-directory.ts";
import PriorityList from "#/lib/components/PriorityList.svelte";
import { iconImages } from "#/lib/presentation/artwork.ts";
import { libraryName } from "#/lib/presentation/connections.ts";

type PriorityItem = { id: string; libraryId: string; [SHADOW_ITEM_MARKER_PROPERTY_NAME]?: boolean };

type Props = {
  directory: LibraryDirectory;
  sourceOrder: string[];
  destinationOrder: string[];
  sources: string[];
  destinations: string[];
  reviewRemovals: boolean;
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
  reviewRemovals = $bindable(),
  createEntries = $bindable(),
  canCreate,
  sourceMissing = false,
  destinationMissing = false,
  ontoggle,
  onreorder,
}: Props = $props();

const zone = $props.id();
const keyboardHelp = `${zone}-reorder-help`;
let dragging = $state(false);
const priority: PriorityItem[] = $derived(sourceOrder.map((id) => ({ id, libraryId: id })));
const reorderable = $derived(sourceOrder.length > 1);
const available = $derived(new Set(directory.libraries.map(({ library }) => library.id)));

const title = (entry?: LibraryDirectoryEntry) => entry?.library.displayName ?? libraryName(entry);
const context = (entry?: LibraryDirectoryEntry) =>
  entry
    ? joined(
        entry.connection.displayName,
        entry.providerName !== entry.connection.displayName && entry.providerName,
        entry.library.accountDisplayName,
      )
    : "This library is no longer listed in Connections.";
</script>

{#snippet header(label: string, reading: boolean)}
  {const missing = $derived(reading ? sourceMissing : destinationMissing)}
  <div class="space-y-1 border-b border-border-subtle bg-surface-raised/45 px-4 py-3.5">
    <div class="flex items-center justify-between gap-2">
      <h3 class="flex items-center gap-2 text-label font-semibold">
        {#if reading}
          <ArrowDownLeft
            size={16}
            class="text-info"
            aria-hidden="true"
          />
        {:else}
          <ArrowUpRight
            size={16}
            class="text-accent"
            aria-hidden="true"
          />
        {/if}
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
  {const entry = $derived(directory.byId.get(id))}
  {const images = $derived(
    entry ? iconImages(entry.library.icon, entry.connection.icon, entry.connection.providerIcon) : [],
  )}
  {const conflict = $derived(opposite ? `Selected in ${role === "sources" ? "Write to" : "Read from"}` : undefined)}
  {const conflictId = $derived(`${zone}-${role}-${id}-conflict`)}
  <label
    class={["flex min-w-0 flex-1 items-center gap-3", opposite && "text-text-muted"]}
    title={conflict}
  >
    <Checkbox
      title={conflict ?? `${role === "sources" ? "Read from" : "Write to"} ${title(entry)}`}
      checked={selected}
      disabled={dragging || opposite || (!selected && !available.has(id))}
      aria-describedby={conflict ? conflictId : undefined}
      onCheckedChange={() => ontoggle(role, id)}
    />
    {#if images.length}
      <MediaArtwork
        shape="square"
        frame="thumbnail"
        class="size-8 shrink-0"
        {images}
      />
    {/if}
    <span class="min-w-0">
      <span class={["block wrap-anywhere text-label font-medium", selected && "text-accent"]}>{title(entry)}</span>
      <span class="block wrap-anywhere text-meta text-text-muted">{context(entry)}</span>
    </span>
  </label>
  {#if conflict}
    <span
      id={conflictId}
      class="sr-only"
    >
      {conflict}
    </span>
  {/if}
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
    {#snippet actions()}
      <Button
        size="sm"
        href={resolve("integrations/connections")}
      >
        Manage connections
      </Button>
    {/snippet}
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
        <PriorityList
          label="Source order"
          class="divide-y divide-border-subtle"
          items={priority}
          disabled={!reorderable}
          bind:dragging
          onreorder={(order) => onreorder(order.map(({ libraryId }) => libraryId))}
        >
          {#snippet children(item, _, handleId)}
            {const label = $derived(title(directory.byId.get(item.libraryId)))}
            <li
              aria-label={label}
              data-is-dnd-shadow-item-hint={item[SHADOW_ITEM_MARKER_PROPERTY_NAME] || undefined}
              class={["flex min-w-0 items-center gap-2 px-4 py-2.5", sources.includes(item.libraryId) && "bg-accent/5"]}
            >
              {@render library(
                "sources",
                item.libraryId,
                sources.includes(item.libraryId),
                destinations.includes(item.libraryId),
              )}
              {#if reorderable}
                <span
                  {@attach fromAction(dragHandle)}
                  role="button"
                  tabindex={0}
                  id={handleId}
                  aria-label={`Reorder ${label}`}
                  aria-describedby={keyboardHelp}
                  title={`Reorder ${label}`}
                  class="flex size-7 shrink-0 touch-none items-center justify-center rounded-control text-text-muted outline-none hover:bg-white/4 hover:text-text-primary focus-visible:ring-2 focus-visible:ring-accent"
                >
                  <GripVertical
                    size={16}
                    aria-hidden="true"
                  />
                </span>
              {/if}
            </li>
          {/snippet}
        </PriorityList>
      {:else}
        <p class="px-4 py-4 text-meta text-text-muted">No source libraries available</p>
      {/if}
      <CheckboxField
        class="border-t border-border-subtle px-4 py-3"
        label="Review confirmed removals"
        description={sources.length === 1
          ? "Confirm each removal before deleting a matching entry. Some providers keep activity and history."
          : "Select exactly one source to review removals."}
        disabled={dragging || (sources.length !== 1 && !reviewRemovals)}
        bind:checked={reviewRemovals}
      />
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
          class="divide-y divide-border-subtle"
        >
          {#each destinationOrder as id (id)}
            <li class={["flex min-w-0 items-center gap-2 px-4 py-2.5", destinations.includes(id) && "bg-accent/5"]}>
              {@render library("destinations", id, destinations.includes(id), sources.includes(id))}
            </li>
          {/each}
        </ul>
        <CheckboxField
          class="border-t border-border-subtle px-4 py-3"
          label="Create missing entries"
          description={canCreate
            ? "Add items the destination can identify, even if they aren't in its library yet."
            : "Choose a destination that can add new entries for this data."}
          disabled={!canCreate || dragging}
          bind:checked={createEntries}
        />
      {:else}
        <p class="px-4 py-4 text-meta text-text-muted">No destination libraries available</p>
      {/if}
    </Panel>
  </div>
{/if}
