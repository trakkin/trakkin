<script lang="ts">
import ChevronRight from "@lucide/svelte/icons/chevron-right";
import File from "@lucide/svelte/icons/file";
import Folder from "@lucide/svelte/icons/folder";
import FolderOpen from "@lucide/svelte/icons/folder-open";
import Server from "@lucide/svelte/icons/server";
import { IconButton, MediaArtwork } from "@trakkin/svelte";
import type { CatalogEntry } from "#/lib/api/catalog.ts";
import { artworkImages } from "#/lib/presentation/artwork.ts";
import type { CatalogRow } from "#/routes/catalog/listing.ts";
import type { CatalogLayout } from "#/routes/catalog/page-layout.ts";
import type { CatalogViewMode } from "#/routes/catalog/preferences.ts";

type Props = {
  rows: CatalogRow[];
  view: CatalogViewMode;
  layout?: CatalogLayout;
  selected: string;
  onopen: (row: CatalogRow, trigger: HTMLButtonElement) => void;
  onbrowse: (entry: CatalogEntry) => void;
};

let { rows, view, layout, selected, onopen, onbrowse }: Props = $props();
const grid = $derived(view === "grid");
const media = $derived(rows[0]?.type === "entry");
const hasLocations = $derived(rows.some((row) => row.type === "entry" && row.location));
const listName = $derived(
  media ? "Catalog entries" : rows[0]?.type === "source" ? "Catalog sources" : "Catalog connections",
);
</script>

{#snippet artwork(row: CatalogRow, active: boolean)}
  {const shape = $derived(grid && row.type === "entry" ? "portrait" : "square")}
  <MediaArtwork
    class={grid
      ? [
          "w-full transition duration-200 group-hover/card:-translate-y-0.5 group-hover/card:border-border-strong group-hover/card:shadow-xl motion-reduce:translate-none",
          layout && "min-h-0 flex-1",
          active && "border-accent/70 ring-1 ring-accent/35",
        ]
      : "size-8 shrink-0"}
    {shape}
    frame={grid ? "card" : "thumbnail"}
    images={row.type === "entry" ? artworkImages(row.entry.item.artwork, shape) : row.images}
    children={grid && row.type === "entry" ? caption : undefined}
  >
    {#snippet placeholder()}
      {const Icon = $derived(
        row.type === "entry" ? (row.entry.hasChildren ? Folder : File) : row.type === "connection" ? Server : Folder,
      )}
      <Icon
        size={grid ? (row.type === "entry" ? 28 : 36) : 16}
        strokeWidth={1.5}
        class="text-text-muted transition-colors group-hover/card:text-text-secondary"
        aria-hidden="true"
      />
    {/snippet}
  </MediaArtwork>
  {#snippet caption()}
    <span
      class="absolute inset-x-0 bottom-0 p-2.5 text-label font-semibold text-white @max-[7rem]:p-1.5 @max-[7rem]:text-meta"
    >
      <span class="line-clamp-2 wrap-anywhere">{row.name}</span>
    </span>
  {/snippet}
{/snippet}

<div class="@container">
  <div class={grid ? undefined : "overflow-hidden rounded-panel border border-border-subtle bg-surface-panel"}>
    {#if !grid}
      <div
        aria-hidden="true"
        class="catalog-list-row hidden h-8 items-center border-b border-border-subtle bg-surface-raised text-meta font-medium text-text-muted @xl:grid"
      >
        <span class="pl-3">Name</span><span>Type</span><span>{media ? "Provider key" : "Details"}</span>
      </div>
    {/if}
    <ul
      aria-label={listName}
      class={[
        grid ? "grid" : "divide-y divide-border-subtle",
        grid &&
          !layout &&
          "grid-cols-[repeat(auto-fill,minmax(min(100%,8rem),1fr))] gap-3 @xl:grid-cols-[repeat(auto-fill,minmax(9rem,1fr))] @xl:gap-4",
      ]}
      style:grid-template-columns={grid && layout ? `repeat(${layout.columns}, minmax(0, 1fr))` : undefined}
      style:gap={grid && layout ? `${layout.gap}px` : undefined}
    >
      {#each rows as row (`${row.type}:${row.id}`)}
        {const active = $derived(row.type === "entry" && selected === row.id)}
        {const action = $derived(row.type === "entry" ? `Inspect ${row.name}` : `Open ${row.type} ${row.label}`)}
        <li
          style:height={layout ? `${layout.rowHeight}px` : undefined}
          class={[
            "group/card relative min-w-0",
            grid && "@container",
            !grid && "catalog-list-row interactive-row grid items-center",
            !grid && active && "bg-accent/8 shadow-[inset_2px_0_var(--accent)]",
          ]}
        >
          <button
            type="button"
            aria-label={action}
            title={row.type === "entry" ? `${row.name} \u00b7 ${row.details}` : row.label}
            aria-pressed={row.type === "entry" ? active : undefined}
            data-connection-id={row.type === "connection" ? row.id : undefined}
            data-source-id={row.type === "source" ? row.id : undefined}
            class={[
              "min-w-0 cursor-pointer text-left outline-none focus-visible:ring-2 focus-visible:ring-accent",
              grid
                ? "flex h-full w-full flex-col rounded-panel focus-visible:ring-offset-2 focus-visible:ring-offset-surface-workspace"
                : "grid grid-cols-subgrid items-center pl-3 focus-visible:ring-inset",
              !grid && (layout ? "h-full" : "py-2"),
              !grid && (row.type === "entry" && row.entry.hasChildren ? "col-span-2 @xl:col-span-3" : "col-span-full"),
            ]}
            onclick={(event) => onopen(row, event.currentTarget)}
          >
            {#if grid}
              {@render artwork(row, active)}
              {#if row.type !== "entry"}<span class="mt-2 block truncate text-label font-semibold">
                  {row.name}
                </span>{/if}
              {const subtitle = $derived(
                row.type === "entry" ? row.location || (hasLocations ? "Top level" : "") : row.details,
              )}
              {#if subtitle}<span
                  class="mt-1 block shrink-0 truncate text-meta text-text-muted"
                  title={subtitle}
                >
                  {subtitle}
                </span>{/if}
            {:else}
              <span class="flex min-w-0 items-center gap-2.5">
                {@render artwork(row, active)}
                <span class="min-w-0">
                  <span class="block truncate text-label font-medium text-text-primary">{row.name}</span>
                  {#if row.type === "entry" && row.location}<span
                      class="block truncate text-meta text-text-muted"
                      title={row.location}
                    >
                      {row.location}
                    </span>{/if}
                  <span class="block truncate text-meta text-text-muted @xl:hidden">{row.details}</span>
                </span>
              </span>
              <span class="truncate text-meta capitalize text-text-muted @xl:text-label">{row.typeLabel}</span>
              <span class={["hidden truncate text-meta text-text-muted @xl:block", media && "font-mono"]}>
                {row.details}
              </span>
              {#if !media}<ChevronRight
                  class="mx-auto text-text-muted"
                  size={14}
                  aria-hidden="true"
                />{/if}
            {/if}
          </button>
          {#if row.type === "entry" && row.entry.hasChildren}
            <div
              class={grid
                ? "absolute top-2 right-2 transition-opacity [@media(hover:hover)]:opacity-0 group-hover/card:opacity-100 focus-within:opacity-100"
                : "flex justify-center"}
            >
              <IconButton
                label={`Browse ${row.name}`}
                icon={FolderOpen}
                size="sm"
                onclick={() => onbrowse(row.entry)}
                class={grid
                  ? "bg-black/75 text-white shadow-lg backdrop-blur-sm hover:bg-accent hover:text-accent-contrast"
                  : undefined}
              />
            </div>
          {/if}
        </li>
      {/each}
    </ul>
  </div>
</div>

<style>
.catalog-list-row {
  grid-template-columns: minmax(0, 1fr) fit-content(28%) 2.5rem;
  column-gap: 0.5rem;
}
@container (width >= 36rem) {
  .catalog-list-row {
    grid-template-columns: minmax(0, 1fr) 7rem minmax(0, 0.7fr) 2.5rem;
    column-gap: 1rem;
  }
}
</style>
