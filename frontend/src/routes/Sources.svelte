<script lang="ts">
import { listSources, type Connection } from "$/lib/api";
import Notice from "$/lib/components/Notice.svelte";
import { resolve } from "$app/paths";

type Props = {
  connection: Connection;
};

let { connection }: Props = $props();
</script>

{#await listSources(connection.id)}
  <p class="text-muted">Loading&hellip;</p>
{:then sources}
  <ul class="divide-y divide-line rounded-md border border-line bg-panel">
    {#each sources as { key, name } (key)}
      <li>
        <a
          href={resolve("/connections/[id]/sources/[source]", { id: connection.id, source: key })}
          class="block px-4 py-3 hover:text-accent">{name}</a
        >
      </li>
    {:else}
      <li class="px-4 py-3 text-muted">This account has no libraries.</li>
    {/each}
  </ul>
{:catch error}
  <Notice>{error.message}</Notice>
{/await}
