<script lang="ts">
import type { CatalogEntry } from "$/lib/api/catalog";
import type { CatalogRow } from "$/routes/catalog/listing";
import { ChevronRight, File, Folder, FolderOpen, Server } from "@lucide/svelte";
import { IconButton } from "@trakkin/svelte";

type Props = {
  rows: CatalogRow[];
  selected: string;
  onopen: (row: CatalogRow, trigger: HTMLButtonElement) => void;
  onbrowse: (entry: CatalogEntry) => void;
};

let { rows, selected, onopen, onbrowse }: Props = $props();
const media = $derived(rows[0]?.type === "entry");
const listName = $derived(
  media ? "Catalog entries" : rows[0]?.type === "source" ? "Catalog sources" : "Catalog connections",
);
</script>

<div class="@container">
  <div class="overflow-hidden rounded-panel border border-border-subtle bg-surface-panel">
    <div
      aria-hidden="true"
      class="catalog-list-row hidden h-8 items-center border-b border-border-subtle bg-surface-raised text-meta font-medium text-text-muted @xl:grid"
    >
      <span class="pl-3">Name</span><span>Type</span><span>{media ? "Provider key" : "Details"}</span>
    </div>
    <ul
      aria-label={listName}
      class="divide-y divide-border-subtle"
    >
      {#each rows as row (`${row.type}:${row.id}`)}
        {@const active = row.type === "entry" && selected === row.id}
        {@const action = row.type === "entry" ? `Inspect ${row.name}` : `Open ${row.type} ${row.label}`}
        {@const Icon =
          row.type === "entry" ? (row.entry.hasChildren ? Folder : File) : row.type === "connection" ? Server : Folder}
        <li
          class={[
            "catalog-list-row interactive-row grid min-w-0 items-center",
            active && "bg-accent/8 shadow-[inset_2px_0_var(--accent)]",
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
              "grid min-w-0 cursor-pointer grid-cols-subgrid items-center py-2 pl-3 text-left outline-none focus-visible:ring-2 focus-visible:ring-accent focus-visible:ring-inset",
              row.type === "entry" && row.entry.hasChildren ? "col-span-2 @xl:col-span-3" : "col-span-full",
            ]}
            onclick={(event) => onopen(row, event.currentTarget)}
          >
            <span class="flex min-w-0 items-center gap-2.5">
              <Icon
                size={16}
                strokeWidth={1.5}
                class="shrink-0 text-text-muted"
                aria-hidden="true"
              />
              <span class="min-w-0">
                <span class="block truncate text-label font-medium text-text-primary">{row.name}</span>
                {#if row.type === "entry" && row.location}<span
                    class="block truncate text-meta text-text-muted"
                    title={row.location}>{row.location}</span
                  >{/if}
                <span class="block truncate text-meta text-text-muted @xl:hidden">{row.details}</span>
              </span>
            </span>
            <span class="truncate text-meta capitalize text-text-muted @xl:text-label">{row.typeLabel}</span>
            <span class={["hidden truncate text-meta text-text-muted @xl:block", media && "font-mono"]}
              >{row.details}</span
            >
            {#if !media}<ChevronRight
                class="mx-auto text-text-muted"
                size={14}
                aria-hidden="true"
              />{/if}
          </button>
          {#if row.type === "entry" && row.entry.hasChildren}
            <div class="flex justify-center">
              <IconButton
                label={`Browse ${row.name}`}
                icon={FolderOpen}
                size="sm"
                onclick={() => onbrowse(row.entry)}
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
