<script lang="ts">
import { LoadingState, Notice, PageFrame, UnavailableState } from "@trakkin/svelte";
import { onMount } from "svelte";
import { getErrorMessage } from "#/lib/api/client.ts";
import { latestRequest } from "#/lib/api/latest-request.ts";
import { loadLibraryDirectory, type LibraryDirectory } from "#/lib/api/library-directory.ts";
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
