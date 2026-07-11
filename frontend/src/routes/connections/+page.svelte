<script lang="ts">
import { deleteConnection, listConnections, listProviders, type Connection, type Provider } from "$/lib/api";
import Button from "$/lib/components/Button.svelte";
import Notice from "$/lib/components/Notice.svelte";
import ConnectionForm from "$/routes/connections/ConnectionForm.svelte";
import { onMount } from "svelte";

let connections = $state.raw<Connection[]>();
let providers = $state.raw<Provider[]>([]);
let adding = $state("");
let error = $state("");

onMount(refresh);

async function refresh() {
  error = "";
  try {
    [connections, providers] = await Promise.all([listConnections(), listProviders()]);
  } catch (cause) {
    error = cause instanceof Error ? cause.message : "The connections could not be loaded";
  }
}

async function remove({ id, displayName }: Connection) {
  if (!confirm(`Remove ${displayName}? Its settings are deleted too.`)) return;
  try {
    await deleteConnection(id);
    await refresh();
  } catch (cause) {
    error = cause instanceof Error ? cause.message : "The connection could not be removed";
  }
}

async function created() {
  adding = "";
  await refresh();
}
</script>

<svelte:head>
  <title>Connections &middot; Trakkin</title>
</svelte:head>

<h1 class="mb-4 text-xl font-semibold">Connections</h1>
{#if error}<Notice>{error}</Notice>{/if}
{#if connections}
  <ul class="mb-6 divide-y divide-line rounded-md border border-line bg-panel">
    {#each connections as connection (connection.id)}
      <li class="flex items-center justify-between gap-4 px-4 py-3">
        <span>{connection.displayName} <span class="text-muted">{connection.providerId}</span></span>
        <Button
          aria-label={`Remove ${connection.displayName}`}
          onclick={() => remove(connection)}>Remove</Button
        >
      </li>
    {:else}
      <li class="px-4 py-3 text-muted">Nothing is connected yet.</li>
    {/each}
  </ul>

  <h2 class="mb-2 font-medium">Add a connection</h2>
  {#if providers.length}
    <div class="mb-4 flex flex-wrap gap-2">
      {#each providers as { id } (id)}
        <Button
          aria-pressed={adding === id}
          onclick={() => (adding = id)}>{id}</Button
        >
      {/each}
    </div>
  {:else}
    <p class="text-muted">No providers are installed.</p>
  {/if}
  {#key adding}
    {#if adding}<ConnectionForm
        provider={adding}
        oncreated={created}
      />{/if}
  {/key}
{:else if !error}
  <p class="text-muted">Loading&hellip;</p>
{/if}
