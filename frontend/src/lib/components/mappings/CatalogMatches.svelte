<script lang="ts">
import ArrowUpRight from "@lucide/svelte/icons/arrow-up-right";
import Library from "@lucide/svelte/icons/library";
import { MediaArtwork } from "@trakkin/svelte";
import { getAbortSignal } from "svelte";
import { catalogHref, getCatalogItem } from "#/lib/api/catalog.ts";
import type { MappingCatalogItem } from "#/lib/api/generated/client.ts";
import CatalogMetadata from "#/lib/components/catalog/CatalogMetadata.svelte";
import { artworkImages } from "#/lib/presentation/artwork.ts";

type Props = { items: MappingCatalogItem[]; mode?: "summary" | "links" | "details" };
let { items, mode = "links" }: Props = $props();
</script>

{#snippet artwork(item: MappingCatalogItem)}
  {const images = $derived(artworkImages(item.artwork, "portrait"))}
  {#if images.length}
    <MediaArtwork
      frame="thumbnail"
      class={["shrink-0", mode === "summary" ? "size-4 sm:h-6" : "w-7"]}
      {images}
    />
  {:else}
    <Library
      size={15}
      class="shrink-0 text-text-muted"
      aria-hidden="true"
    />
  {/if}
{/snippet}

{#if mode === "summary" && items.length}
  {const item = $derived(items[0])}
  <span class="flex min-w-0 items-center gap-2 sm:max-w-[45%]">
    <span class="sr-only">In catalog</span>
    {@render artwork(item)}
    <span
      class="truncate text-label leading-4 font-medium"
      title={item.title}
    >
      {item.title || item.itemKey}
    </span>
    {#if items.length > 1}<span class="shrink-0 text-meta text-text-muted">+{items.length - 1}</span>{/if}
  </span>
{:else if items.length}
  <section
    aria-label="In catalog"
    class="@container grid gap-2"
  >
    <h4 class="text-meta font-medium text-text-muted">In catalog</h4>
    <div class="grid gap-2 @2xl:grid-cols-2">
      {#each items as item (item.reference)}
        {const source = $derived([...new Set([item.connectionName, item.sourceName])].join(" \u00b7 "))}
        <div class="min-w-0 rounded-control border border-border-subtle bg-white/2">
          <a
            class="group flex items-center gap-2 rounded-control px-2 py-1.5 hover:bg-white/5"
            href={catalogHref(item.connectionId, item.sourceId, item.itemKey)}
          >
            {@render artwork(item)}
            <span class="grid min-w-0 gap-0.5">
              <span
                class="truncate text-label font-medium"
                title={item.title}
              >
                {item.title || item.itemKey}
              </span>
              <span
                class="truncate text-meta text-text-muted"
                title={source}
              >
                {source}
              </span>
              <span class="text-meta wrap-anywhere text-text-secondary">
                {item.direct ? "Identifier" : "Sequence"}: <code>{item.reference}</code>
              </span>
            </span>
            <ArrowUpRight
              size={14}
              aria-hidden="true"
              class="ml-auto shrink-0 text-text-muted group-hover:text-accent"
            />
          </a>
          {#if mode === "details"}
            <div class="border-t border-border-subtle px-2 py-1.5 empty:hidden">
              {#await getCatalogItem(item.sourceId, item.itemKey, getAbortSignal()) then entry}
                <CatalogMetadata metadata={entry.metadata} />
              {:catch}
                <p class="text-meta text-text-muted">Could not load item metadata.</p>
              {/await}
            </div>
          {/if}
        </div>
      {/each}
    </div>
  </section>
{/if}
