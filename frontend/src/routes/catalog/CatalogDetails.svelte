<script lang="ts">
import FolderOpen from "@lucide/svelte/icons/folder-open";
import ScanLine from "@lucide/svelte/icons/scan-line";
import X from "@lucide/svelte/icons/x";
import { Button, IconButton, LoadingState, MediaArtwork, Notice, Tabs, type ArtworkImage } from "@trakkin/svelte";
import { SvelteSet } from "svelte/reactivity";
import { type CatalogEntry, getCatalogItem } from "#/lib/api/catalog.ts";
import { getErrorMessage } from "#/lib/api/client.ts";
import { latestRequest } from "#/lib/api/latest-request.ts";
import CatalogMetadata from "#/lib/components/catalog/CatalogMetadata.svelte";
import { sessionRequest } from "#/lib/state/session.ts";
import CatalogHistory from "#/routes/catalog/CatalogHistory.svelte";
import CatalogMappings from "#/routes/catalog/CatalogMappings.svelte";
import CatalogRecovery from "#/routes/catalog/CatalogRecovery.svelte";
import CatalogState from "#/routes/catalog/CatalogState.svelte";
import { entryName } from "#/routes/catalog/listing.ts";

type Props = {
  entry: CatalogEntry;
  sourceId: string;
  sourceName: string;
  images: ArtworkImage[];
  onclose: () => void;
  onbrowse: () => void;
  onscan: () => Promise<void>;
  scanning?: boolean;
};

let { entry, sourceId, sourceName, images, onclose, onbrowse, onscan, scanning = false }: Props = $props();

const visited = new SvelteSet<string>();
const request = latestRequest();
const title = $derived(entryName(entry));
let item = $derived(entry.item);
let loading = $state(false);
let error = $state("");

$effect(() => {
  loading = true;
  void refresh();
  return request.cancel;
});

async function refresh() {
  const signal = request.start(sessionRequest().signal);
  error = "";
  try {
    const current = await getCatalogItem(sourceId, entry.item.key, signal);
    if (!signal.aborted) item = current;
  } catch (cause) {
    if (!signal.aborted) error = getErrorMessage(cause, "State could not be refreshed.");
  } finally {
    if (!signal.aborted) loading = false;
  }
}
</script>

<section
  aria-label={`Catalog details for ${title}`}
  class="@container min-h-full min-w-0"
>
  {#if images.length}
    <div class="hidden h-32 overflow-hidden border-b border-border-subtle lg:block">
      <MediaArtwork
        alt={`Artwork for ${title}`}
        class="h-full w-full"
        frame="bleed"
        shape="landscape"
        {images}
      />
    </div>
  {/if}
  <header class="flex items-start justify-between gap-3 px-5 pt-5 pb-4">
    <div class="min-w-0">
      <h2 class="wrap-anywhere text-heading leading-6 font-semibold">{title}</h2>
      <p class="mt-1 truncate text-meta text-text-muted">{sourceName}</p>
    </div>
    <div class="control-group shrink-0">
      <IconButton
        label="Scan source"
        title="Scan catalog and state"
        loading={scanning}
        icon={ScanLine}
        onclick={onscan}
        size="sm"
      />
      <IconButton
        label="Close catalog details"
        onclick={onclose}
        size="sm"
        icon={X}
      />
    </div>
  </header>
  {#if entry.hasChildren}
    <div class="px-5 pb-3">
      <Button
        size="sm"
        variant="ghost"
        icon={FolderOpen}
        onclick={onbrowse}
      >
        Browse collection
      </Button>
    </div>
  {/if}
  <Tabs.Root
    value="overview"
    onValueChange={(tab) => visited.add(tab)}
  >
    <div class="sticky top-0 z-10 border-b border-border-subtle bg-surface-overlay px-5">
      <Tabs.List
        aria-label="Catalog detail sections"
        class="w-full justify-between"
      >
        <Tabs.Trigger value="overview">Overview</Tabs.Trigger>
        <Tabs.Trigger value="state">State & history</Tabs.Trigger>
        <Tabs.Trigger value="mappings">Mappings</Tabs.Trigger>
      </Tabs.List>
    </div>
    <div class="px-5 pb-6">
      {#if error}
        <Notice
          tone="warning"
          class="mt-3"
        >
          {error}
          {#snippet actions()}<Button
              size="sm"
              variant="ghost"
              onclick={refresh}
            >
              Retry details
            </Button>{/snippet}
        </Notice>
      {/if}
      <Tabs.Content value="overview">
        <div class="border-b border-border-subtle py-3 empty:hidden">
          <CatalogMetadata metadata={item.metadata} />
        </div>
        <dl class="grid gap-3 pt-3 text-label">
          <div>
            <dt class="text-meta text-text-muted">Library status</dt>
            <dd class="mt-1 text-text-secondary">{item.state?.tracked === false ? "Outside library" : "In library"}</dd>
          </div>
          <div>
            <dt class="text-meta text-text-muted">Provider key</dt>
            <dd class="mt-1 font-mono text-meta wrap-anywhere text-text-secondary">{item.key}</dd>
          </div>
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
              onchanged={refresh}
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
</section>
