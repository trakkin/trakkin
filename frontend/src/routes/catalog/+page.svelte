<script lang="ts">
import { page } from "$app/state";
import Check from "@lucide/svelte/icons/check";
import ChevronsUpDown from "@lucide/svelte/icons/chevrons-up-down";
import Library from "@lucide/svelte/icons/library";
import { Button, DropdownMenu, LoadingState, MediaArtwork, Notice, PageFrame, UnavailableState } from "@trakkin/svelte";
import { joined } from "@trakkin/svelte/format";
import { onMount } from "svelte";
import { getErrorMessage } from "#/lib/api/client.ts";
import { latestRequest } from "#/lib/api/latest-request.ts";
import { loadLibraryDirectory, type LibraryDirectory } from "#/lib/api/library-directory.ts";
import { iconImages } from "#/lib/presentation/artwork.ts";
import { catalogHref } from "#/lib/presentation/links.ts";
import CatalogBrowser from "#/routes/catalog/CatalogBrowser.svelte";

let data = $state<LibraryDirectory | null>(null);
let loading = $state(true);
let error = $state("");
const request = latestRequest();
onMount(() => {
  void refresh();
  return request.cancel;
});

async function refresh() {
  const signal = request.start();
  loading = true;
  error = "";
  try {
    const snapshot = await loadLibraryDirectory(signal);
    if (!signal.aborted) data = snapshot;
  } catch (cause) {
    if (!signal.aborted) error = getErrorMessage(cause, "Couldn't load the catalog.");
  } finally {
    if (!signal.aborted) loading = false;
  }
}
</script>

<PageFrame
  title="Catalog"
  refresh={{ label: "Refresh catalog", loading, disabled: !data, onclick: refresh }}
>
  {#snippet actions()}
    {#if data && data.libraries.length > 1}
      <DropdownMenu.Root>
        <DropdownMenu.Trigger>
          {#snippet child({ props })}
            <Button
              {...props}
              aria-label="Switch library"
              icon={Library}
            >
              <span class="hidden min-[26rem]:inline">Switch library</span>
              <ChevronsUpDown
                size={13}
                aria-hidden="true"
                class="text-text-muted"
              />
            </Button>
          {/snippet}
        </DropdownMenu.Trigger>
        <DropdownMenu.Content
          align="end"
          class="w-72 max-w-[calc(100vw-1rem)]"
        >
          {#each data.libraries as { connection, library } (library.id)}
            {const current = $derived(page.url.searchParams.get("library") === library.id)}
            {const context = $derived(joined(connection.displayName, library.accountDisplayName))}
            <DropdownMenu.Item textValue={library.displayName}>
              {#snippet child({ props })}
                <a
                  {...props}
                  href={catalogHref(connection.id, library.id)}
                  aria-current={current ? "true" : undefined}
                  title={joined(library.displayName, context)}
                >
                  <MediaArtwork
                    images={iconImages(library.icon, connection.icon, connection.providerIcon)}
                    frame="thumbnail"
                    shape="square"
                    class="size-8 shrink-0"
                  >
                    {#snippet placeholder()}
                      <Library
                        size={14}
                        aria-hidden="true"
                      />
                    {/snippet}
                  </MediaArtwork>
                  <span class="min-w-0 flex-1">
                    <span class="block truncate">{library.displayName}</span>
                    <span class="block truncate text-meta text-text-muted">{context}</span>
                  </span>
                  {#if current}
                    <Check
                      size={15}
                      class="shrink-0 text-accent"
                      aria-hidden="true"
                    />
                  {/if}
                </a>
              {/snippet}
            </DropdownMenu.Item>
          {/each}
        </DropdownMenu.Content>
      </DropdownMenu.Root>
    {/if}
  {/snippet}
  {#if loading && !data}
    <LoadingState label="Loading catalog&hellip;" />
  {:else if !data}
    <UnavailableState
      title="Catalog unavailable"
      description={error}
      onretry={refresh}
    />
  {:else}
    {#if error}
      <Notice
        banner
        dismiss={{ label: "Dismiss refresh error", onclick: () => (error = "") }}
      >
        {error}
      </Notice>
    {/if}
    <CatalogBrowser
      {data}
      onreload={refresh}
    />
  {/if}
</PageFrame>
