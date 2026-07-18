<script lang="ts">
import { discoverSources, listSources, type ConnectionResponse } from "$/lib/api/generated/client";
import Button from "$/lib/components/Button.svelte";
import Notice from "$/lib/components/Notice.svelte";
import { resolve } from "$app/paths";
import { untrack } from "svelte";

type Props = {
  connection: ConnectionResponse;
};

let { connection }: Props = $props();

let sources = $state.raw(untrack(() => listSources(connection.id)));
</script>

<div class="mb-2 flex items-center justify-between">
  <h2 class="font-medium">{connection.displayName}</h2>
  <Button
    aria-label={`Look for new libraries on ${connection.displayName}`}
    onclick={() => (sources = discoverSources(connection.id))}>Refresh</Button
  >
</div>
{#await sources}
  <p class="text-muted">Loading&hellip;</p>
{:then sources}
  <ul class="divide-y divide-line rounded-md border border-line bg-panel">
    {#each sources as { id, displayName } (id)}
      <li>
        <a
          href={resolve("/catalog/[source]", { source: id })}
          class="block px-4 py-3 hover:text-accent">{displayName}</a
        >
      </li>
    {:else}
      <li class="px-4 py-3 text-muted">This account has no libraries.</li>
    {/each}
  </ul>
{:catch error}
  <Notice>{error.message}</Notice>
{/await}
