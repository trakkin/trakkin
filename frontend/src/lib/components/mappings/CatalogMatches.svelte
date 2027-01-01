<script lang="ts">
import ArrowUpRight from "@lucide/svelte/icons/arrow-up-right";
import Library from "@lucide/svelte/icons/library";
import { MediaArtwork, SectionHeading } from "@trakkin/svelte";
import { joined } from "@trakkin/svelte/format";
import type { MappingCatalogItem } from "#/lib/api/generated/client.ts";
import { artworkImages } from "#/lib/presentation/artwork.ts";
import { catalogHref } from "#/lib/presentation/links.ts";

type Props = { items: MappingCatalogItem[] };

let { items }: Props = $props();
</script>

{#snippet artwork(item: MappingCatalogItem)}
  {const images = $derived(artworkImages(item.artwork, "portrait"))}
  {#if images.length}
    <MediaArtwork
      frame="thumbnail"
      class="w-7 shrink-0"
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

{#if items.length}
  <section
    aria-label="In catalog"
    class="@container grid gap-2"
  >
    <SectionHeading level={4}>In catalog</SectionHeading>
    <div class="grid gap-2 @2xl:grid-cols-2">
      {#each items as item (item.reference)}
        {const source = $derived(joined(...new Set([item.connectionName, item.libraryName])))}
        <div class="min-w-0 rounded-control border border-border-subtle bg-white/2">
          <a
            class="interactive-row group flex items-center gap-2 rounded-control px-2 py-1.5"
            href={catalogHref(item.connectionId, item.libraryId, item.itemKey)}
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
        </div>
      {/each}
    </div>
  </section>
{/if}
