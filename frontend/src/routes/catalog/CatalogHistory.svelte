<script lang="ts">
import { resolve } from "$app/paths";
import ArrowUpRight from "@lucide/svelte/icons/arrow-up-right";
import History from "@lucide/svelte/icons/history";
import { SectionHeading } from "@trakkin/svelte";
import { formatTimestamp, sentenceLabel } from "@trakkin/svelte/format";
import { listItemEvents, type CatalogEvent, type Item } from "#/lib/api/generated/client.ts";
import { utf8Hex } from "#/lib/api/scalars.ts";
import ResultsFooter from "#/lib/components/ResultsFooter.svelte";
import { PagedResults } from "#/lib/state/paged-results.svelte.ts";

type Props = { libraryId: string; item: Item };

let { libraryId, item }: Props = $props();

const history = new PagedResults<CatalogEvent, string>("Couldn't load history.");

$effect(() => {
  const library = libraryId;
  const key = utf8Hex(item.key);
  history.start(async (cursor, signal) => {
    const { events, nextCursor } = await listItemEvents(library, key, { cursor }, { signal });
    return { items: events, nextCursor };
  });
});
</script>

<section
  aria-label="Activity history"
  class="space-y-2"
>
  <SectionHeading
    icon={History}
    level={3}
  >
    Activity history
  </SectionHeading>
  {#if history.items.length}
    <ul class="divide-y divide-border-subtle">
      {#each history.items as { id, event } (id)}
        <li class="flex flex-wrap justify-between gap-x-3 py-2.5 text-label">
          <span>
            {sentenceLabel(event.kind)}{event.progress ? ` \u00b7 ${event.progress.axis} ${event.progress.count}` : ""}
          </span>
          <span class="text-meta text-text-muted">
            {event.time.kind === "instant" ? formatTimestamp(event.time.value) : event.time.value}
          </span>
        </li>
      {/each}
    </ul>
  {:else if !history.loading && !history.error}
    <p class="text-label text-text-muted">The provider hasn't reported any history for this item.</p>
  {/if}
  <ResultsFooter
    results={history}
    loadingLabel="Loading history&hellip;"
    moreLabel="Load older activity"
  />
  <a
    href={resolve("synchronization")}
    class="inline-flex items-center gap-1 text-meta text-text-muted hover:text-text-primary"
  >
    View synchronization runs<ArrowUpRight
      size={12}
      aria-hidden="true"
    />
  </a>
</section>
