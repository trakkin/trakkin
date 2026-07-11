<script lang="ts">
import { listConnections } from "$/lib/api";
import Notice from "$/lib/components/Notice.svelte";
import Sources from "$/routes/Sources.svelte";
import { resolve } from "$app/paths";
</script>

<svelte:head>
  <title>Trakkin</title>
</svelte:head>

<h1 class="mb-4 text-xl font-semibold">Libraries</h1>
{#await listConnections()}
  <p class="text-muted">Loading&hellip;</p>
{:then connections}
  <div class="grid gap-6">
    {#each connections as connection (connection.id)}
      <section>
        <h2 class="mb-2 font-medium">{connection.displayName}</h2>
        <Sources {connection} />
      </section>
    {:else}
      <p class="text-muted">
        No libraries are connected yet. <a
          href={resolve("/connections")}
          class="text-accent">Add a connection</a
        >
      </p>
    {/each}
  </div>
{:catch error}
  <Notice>{error.message}</Notice>
{/await}
