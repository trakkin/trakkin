<script lang="ts">
import { itemEvents, type CatalogEvent, type Item } from "$/lib/api/generated/client";
import { PagedResults } from "$/lib/api/paged-results.svelte";
import { utf8Hex } from "$/lib/api/scalars";
import { formatInstant, sentenceLabel } from "$/lib/presentation/format";
import { resolve } from "$app/paths";
import { ArrowUpRight, History } from "@lucide/svelte";
import { Button, LoadingState, Notice, SectionHeading } from "@trakkin/svelte";

type Props = { sourceId: string; item: Item };

let { sourceId, item }: Props = $props();
const history = new PagedResults<CatalogEvent, string>("History could not be loaded.");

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
    class="mb-4">Activity history</SectionHeading
  >
  {#if history.items.length}
    <ul class="divide-y divide-border-subtle">
      {#each history.items as { id, event } (id)}
        <li class="flex flex-wrap justify-between gap-x-3 py-2.5 text-label">
          <span
            >{sentenceLabel(event.kind)}{event.progress
              ? ` \u00b7 ${event.progress.axis} ${event.progress.count}`
              : ""}</span
          >
          <span class="text-meta text-text-muted"
            >{event.time.kind === "instant" ? formatInstant(event.time.value) : event.time.value}</span
          >
        </li>
      {/each}
    </ul>
  {:else if history.loading}
    <LoadingState
      inline
      label="Loading history&hellip;"
    />
  {:else if !history.error}
    <p class="text-label text-text-muted">The provider hasn't reported any history for this item.</p>
  {/if}
  {#if history.error}<Notice tone="warning">{history.error}</Notice>{/if}
  {#if history.cursor || history.error}
    <Button
      size="sm"
      variant="ghost"
      loading={history.loading}
      onclick={() => history.load()}
    >
      {history.error ? "Retry history" : "Load earlier activity"}
    </Button>
  {/if}
  <a
    href={resolve("/synchronization")}
    class="mt-5 inline-flex items-center gap-1 text-meta text-text-muted hover:text-text-primary"
  >
    View synchronization runs<ArrowUpRight size={12} />
  </a>
</section>
