<script lang="ts">
import { resolve } from "$app/paths";
import ArrowUpRight from "@lucide/svelte/icons/arrow-up-right";
import History from "@lucide/svelte/icons/history";
import { SectionHeading } from "@trakkin/svelte";
import { sentenceLabel } from "@trakkin/svelte/format";
import { itemEvents, type CatalogEvent, type Item } from "#/lib/api/generated/client.ts";
import { utf8Hex } from "#/lib/api/scalars.ts";
import ResultsFooter from "#/lib/components/ResultsFooter.svelte";
import { formatInstant } from "#/lib/presentation/format.ts";
import { PagedResults } from "#/lib/state/paged-results.svelte.ts";

type Props = { sourceId: string; item: Item };

let { sourceId, item }: Props = $props();

const history = new PagedResults<CatalogEvent, string>("Couldn't load history.");

$effect(() => {
  const source = sourceId;
  const key = utf8Hex(item.key);
  history.start(async (before, signal) => {
    const { events, nextCursor } = await itemEvents(source, key, { before }, { signal });
    return { items: events, nextCursor };
  });
});
</script>

<section
  aria-label="Activity history"
  class="mt-6"
>
  <SectionHeading
    icon={History}
    level={3}
    class="mb-4"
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
            {event.time.kind === "instant" ? formatInstant(event.time.value) : event.time.value}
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
    class="mt-5 inline-flex items-center gap-1 text-meta text-text-muted hover:text-text-primary"
  >
    View synchronization runs<ArrowUpRight size={12} />
  </a>
</section>
