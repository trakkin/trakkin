<script lang="ts">
import { listConnections } from "$/lib/api";
import Notice from "$/lib/components/Notice.svelte";
import { resolve } from "$app/paths";
</script>

<svelte:head>
  <title>Trakkin</title>
</svelte:head>

<h1 class="mb-4 text-xl font-semibold">Libraries</h1>
{#await listConnections()}
  <p class="text-muted">Loading&hellip;</p>
{:then connections}
  <ul class="divide-y divide-line rounded-md border border-line bg-panel">
    {#each connections as { id, name } (id)}
      <li>
        <a
          href={resolve("/connections/[id]", { id })}
          class="block px-4 py-3 hover:text-accent">{name}</a
        >
      </li>
    {:else}
      <li class="px-4 py-3 text-muted">No libraries are connected yet.</li>
    {/each}
  </ul>
{:catch error}
  <Notice>{error.message}</Notice>
{/await}
