<script lang="ts">
import { getErrorMessage } from "$/lib/api/client";
import { listConnections } from "$/lib/api/generated/client";
import Sources from "$/routes/catalog/Sources.svelte";
import { resolve } from "$app/paths";
import { Cable } from "@lucide/svelte";
import { Button, EmptyState, LoadingState, PageFrame, UnavailableState } from "@trakkin/svelte";

let connections = $state.raw(listConnections());
</script>

<PageFrame title="Catalog">
  {#await connections}
    <LoadingState />
  {:then list}
    {#if list.length}
      <div class="page-gutter grid min-h-0 flex-1 content-start gap-6 overflow-y-auto py-4">
        {#each list as connection (connection.id)}
          <section><Sources {connection} /></section>
        {/each}
      </div>
    {:else}
      <EmptyState
        fill
        icon={Cable}
        title="No libraries yet"
        description="Connect an account to see what is in its libraries."
      >
        {#snippet actions()}<Button href={resolve("/integrations/connections")}>Add a connection</Button>{/snippet}
      </EmptyState>
    {/if}
  {:catch error}
    <UnavailableState
      title="Could not load the libraries"
      message={getErrorMessage(error, "The connections could not be loaded")}
      retry={() => (connections = listConnections())}
    />
  {/await}
</PageFrame>
