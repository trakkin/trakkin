<script lang="ts">
import { LoadingState, Notice, PageFrame, UnavailableState } from "@trakkin/svelte";
import { onMount } from "svelte";
import { getErrorMessage } from "#/lib/api/client.ts";
import { latestRequest } from "#/lib/api/latest-request.ts";
import { loadSourceDirectory, type SourceDirectory } from "#/lib/api/source-directory.ts";
import CatalogBrowser from "#/routes/catalog/CatalogBrowser.svelte";

let data = $state<SourceDirectory | null>(null);
let loading = $state(true);
let errorMessage = $state("");
const request = latestRequest();
onMount(() => {
  void refresh();
  return request.cancel;
});

async function refresh() {
  const signal = request.start();
  loading = true;
  errorMessage = "";
  try {
    const snapshot = await loadSourceDirectory(signal);
    if (!signal.aborted) data = snapshot;
  } catch (cause) {
    if (!signal.aborted) errorMessage = getErrorMessage(cause, "Catalog could not be loaded");
  } finally {
    if (!signal.aborted) loading = false;
  }
}
</script>

<PageFrame
  title="Catalog"
  refresh={{ label: "Refresh Catalog", busy: loading, disabled: !data, onclick: refresh }}
>
  {#if loading && !data}
    <LoadingState label="Loading catalog&hellip;" />
  {:else if !data}
    <UnavailableState
      title="Catalog unavailable"
      message={errorMessage}
      retry={refresh}
    />
  {:else}
    {#if errorMessage}<Notice
        banner
        dismiss={{ label: "Dismiss refresh error", onclick: () => (errorMessage = "") }}
      >
        {errorMessage}
      </Notice>{/if}
    <CatalogBrowser
      {data}
      onreload={refresh}
    />
  {/if}
</PageFrame>
