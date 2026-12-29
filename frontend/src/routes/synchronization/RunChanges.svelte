<script lang="ts">
import ChevronRight from "@lucide/svelte/icons/chevron-right";
import { Button, LoadingState, MediaArtwork, Notice } from "@trakkin/svelte";
import { countLabel } from "@trakkin/svelte/format";
import { onDestroy, untrack, type Snippet } from "svelte";
import { getErrorMessage } from "#/lib/api/client.ts";
import {
  runWrites,
  type RunDetail,
  type WriteDetail,
  type WriteGroup,
  type WritesPage,
} from "#/lib/api/generated/client.ts";
import { latestRequest } from "#/lib/api/latest-request.ts";
import { artworkImages } from "#/lib/presentation/artwork.ts";
import { sessionRequest } from "#/lib/state/session.ts";

type Props = {
  detail: RunDetail;
  revision: number;
  group?: WriteGroup;
  destination?: string;
  busy: boolean;
  children: Snippet<[WriteDetail, boolean]>;
};

let { detail, revision, group, destination, busy, children }: Props = $props();
let open = $state(false);
let extra = $state.raw<WritesPage>();
let loadedRevision = $state<number>();
let paging = $state(false);
let error = $state("");
const pages = latestRequest();
const next = $derived(extra ? extra.nextCursor : group ? undefined : detail.nextWriteCursor);
const writes = $derived(group ? (extra?.writes ?? []) : [...detail.writes, ...(extra?.writes ?? [])]);
const images = $derived(group ? artworkImages(group.artwork, "portrait") : []);

onDestroy(pages.cancel);

$effect(() => {
  if (group && !open) return;
  if (!paging && revision !== loadedRevision && (group || extra)) untrack(() => void load(true));
});

async function load(refresh = false) {
  const signal = pages.start(sessionRequest().signal);
  let cursor = refresh ? (group ? undefined : detail.nextWriteCursor) : next;
  const loaded = refresh ? [] : [...(extra?.writes ?? [])];
  const target = refresh ? (extra?.writes.length ?? 0) : loaded.length + 1;
  loadedRevision = revision;
  paging = true;
  error = "";
  try {
    while (cursor || (group && !loaded.length)) {
      const page = await runWrites(
        detail.run.id,
        { cursor: cursor ?? undefined, destination: group?.destination, parent: group?.parent },
        { signal },
      );
      if (signal.aborted) return;
      loaded.push(...page.writes);
      cursor = page.nextCursor;
      if (!cursor || loaded.length >= target) break;
    }
    extra = { writes: loaded, nextCursor: cursor };
  } catch (cause) {
    if (!signal.aborted) {
      if (refresh) extra = undefined;
      error = getErrorMessage(cause, "Could not load changes.");
    }
  } finally {
    if (!signal.aborted) paging = false;
  }
}
</script>

{#snippet list()}
  <ul
    aria-label={group ? `Changes to ${group.title}` : "Run changes"}
    aria-busy={paging || busy}
    class="divide-y divide-border-subtle"
  >
    {#each writes as write (write.id)}
      {@render children(write, paging)}
    {/each}
  </ul>
  {#if error}
    <Notice
      tone="warning"
      banner
    >
      {error}
      {#snippet actions()}<Button
          size="sm"
          onclick={() => void load(!extra)}
        >
          Retry
        </Button>{/snippet}
    </Notice>
  {:else if next}
    <Button
      size="sm"
      disabled={busy}
      class="mx-(--dialog-padding) my-2"
      loading={paging}
      onclick={() => void load()}
    >
      Load more changes
    </Button>
  {:else if paging && !writes.length}
    <LoadingState
      inline
      label="Loading changes&hellip;"
    />
  {:else if group && !writes.length}
    <p class="px-(--dialog-padding) py-3 text-meta text-text-muted">No changes remain in this group.</p>
  {/if}
{/snippet}

{#if group}
  <details
    bind:open
    class="group/parent border-b border-border-subtle"
  >
    <summary
      class="interactive-row flex cursor-pointer list-none items-center gap-2.5 px-(--dialog-padding) py-2.5 focus-visible:ring-2 focus-visible:ring-accent focus-visible:ring-inset [&::-webkit-details-marker]:hidden"
    >
      <ChevronRight
        size={14}
        class="shrink-0 text-text-muted transition-transform group-open/parent:rotate-90"
        aria-hidden="true"
      />
      {#if images.length}<MediaArtwork
          frame="thumbnail"
          class="w-7 shrink-0"
          {images}
        />{/if}
      <span class="min-w-0 flex-1 wrap-anywhere">
        <span class="block text-body font-semibold">{group.title}</span>
        {#if destination}<span class="block text-meta text-text-muted">{destination}</span>{/if}
      </span>
      <span class="max-w-[48%] text-right text-label text-text-secondary tabular-nums">
        {countLabel(group.count, "change")}
        {#if group.pending !== group.count && ["awaiting_review", "previewed"].includes(detail.run.status)}<span
            class="block text-meta text-text-muted"
          >
            {group.pending} pending
          </span>{/if}
        {#if group.entries}<span class="block text-meta">
            {countLabel(group.entries, "new entry", "new entries")}
          </span>{/if}
        {#if group.attention}<span class="block text-meta text-warning">{group.attention} to check</span>{/if}
      </span>
    </summary>
    {#if open}<div class="border-t border-border-subtle bg-surface-canvas/30 sm:pl-5">{@render list()}</div>{/if}
  </details>
{:else}
  {@render list()}
{/if}
