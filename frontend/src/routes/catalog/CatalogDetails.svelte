<script lang="ts">
import FolderOpen from "@lucide/svelte/icons/folder-open";
import { Button, CopyButton, LoadingState, MediaArtwork, Notice, Tabs } from "@trakkin/svelte";
import { SvelteSet } from "svelte/reactivity";
import { type CatalogEntry, getCatalogItem } from "#/lib/api/catalog.ts";
import { getErrorMessage } from "#/lib/api/client.ts";
import type { Item } from "#/lib/api/generated/client.ts";
import { latestRequest } from "#/lib/api/latest-request.ts";
import CatalogMetadata from "#/lib/components/catalog/CatalogMetadata.svelte";
import { artworkImages } from "#/lib/presentation/artwork.ts";
import { sessionRequest } from "#/lib/state/session.ts";
import { trackingSummary } from "#/routes/catalog/catalog-state.ts";
import CatalogHistory from "#/routes/catalog/CatalogHistory.svelte";
import CatalogMappings from "#/routes/catalog/CatalogMappings.svelte";
import CatalogRecovery from "#/routes/catalog/CatalogRecovery.svelte";
import CatalogState from "#/routes/catalog/CatalogState.svelte";
import { entryName } from "#/routes/catalog/listing.ts";

type Props = {
  entry: CatalogEntry;
  sourceId: string;
  sourceName: string;
  onchanged: (item: Item) => void;
  onbrowse: () => void;
};

let { entry, sourceId, sourceName, onchanged, onbrowse }: Props = $props();

const visited = new SvelteSet<string>();
const request = latestRequest();
const title = $derived(entryName(entry));
let item = $derived(entry.item);
const tracking = $derived(trackingSummary(item));
const images = $derived(artworkImages(item.artwork, "portrait"));
let loading = $state(false);
let error = $state("");

$effect(() => {
  loading = true;
  void refresh();
  return request.cancel;
});

async function refresh(changed = false) {
  const signal = request.start(sessionRequest().signal);
  error = "";
  try {
    const current = await getCatalogItem(sourceId, entry.item.key, signal);
    if (signal.aborted) return;
    item = current;
    if (changed) onchanged(current);
  } catch (cause) {
    if (!signal.aborted) error = getErrorMessage(cause, "State could not be refreshed.");
  } finally {
    if (!signal.aborted) loading = false;
  }
}
</script>

<div class="flex items-center gap-4 border-b border-border-subtle bg-surface-raised/40 p-(--dialog-padding)">
  {#if images.length}
    <MediaArtwork
      alt={`Artwork for ${title}`}
      class="w-20 shrink-0"
      {images}
    />
  {/if}
  <div class="min-w-0 space-y-1.5">
    <p class="text-meta wrap-anywhere text-text-muted">Library</p>
    <p class="text-label font-medium wrap-anywhere">
      {[sourceName, ...entry.ancestors.map(({ title }) => title)].join(" / ")}
    </p>
    {#if tracking.description}
      <p class="text-label wrap-anywhere text-text-secondary tabular-nums">{tracking.description}</p>
    {/if}
    {#if entry.hasChildren}
      <Button
        size="sm"
        icon={FolderOpen}
        onclick={onbrowse}
      >
        Browse collection
      </Button>
    {/if}
  </div>
</div>
<Tabs.Root
  value="overview"
  onValueChange={(tab) => visited.add(tab)}
>
  <div class="sticky top-0 z-10 border-b border-border-subtle bg-surface-panel px-(--dialog-padding)">
    <Tabs.List
      aria-label="Catalog detail sections"
      class="w-full justify-between"
    >
      <Tabs.Trigger value="overview">Overview</Tabs.Trigger>
      <Tabs.Trigger value="state">State & history</Tabs.Trigger>
      <Tabs.Trigger value="mappings">Mappings</Tabs.Trigger>
    </Tabs.List>
  </div>
  <div class="px-(--dialog-padding) pb-6">
    {#if error}
      <Notice
        tone="warning"
        class="mt-3"
      >
        {error}
        {#snippet actions()}<Button
            size="sm"
            variant="ghost"
            onclick={() => refresh()}
          >
            Retry details
          </Button>{/snippet}
      </Notice>
    {/if}
    <Tabs.Content value="overview">
      <div class="border-b border-border-subtle py-3 empty:hidden">
        <CatalogMetadata metadata={item.metadata} />
      </div>
      <dl class="grid grid-cols-[auto_minmax(0,1fr)] items-center gap-x-4 gap-y-2 pt-3 text-meta text-text-muted">
        <dt>Library status</dt>
        <dd class="text-text-secondary">{item.state?.tracked === false ? "Outside library" : "In library"}</dd>
        <dt>Provider key</dt>
        <dd class="flex items-center justify-between gap-1 font-mono wrap-anywhere text-text-secondary">
          {item.key}
          <CopyButton
            iconOnly
            value={item.key}
            label="Copy provider key"
          />
        </dd>
      </dl>
    </Tabs.Content>
    <Tabs.Content value="state">
      {#if visited.has("state")}
        {#if loading}
          <LoadingState
            inline
            label="Loading state&hellip;"
          />
        {:else if !error}
          <CatalogState
            {sourceId}
            inspection={item}
            onchanged={() => refresh(true)}
          />
        {/if}
        <div class="mt-4">
          <CatalogRecovery
            {sourceId}
            itemKey={entry.item.key}
          />
        </div>
        <CatalogHistory
          {sourceId}
          item={entry.item}
        />
      {/if}
    </Tabs.Content>
    <Tabs.Content value="mappings">
      {#if visited.has("mappings")}<CatalogMappings
          {sourceId}
          {sourceName}
          item={entry.item}
        />{/if}
    </Tabs.Content>
  </div>
</Tabs.Root>
