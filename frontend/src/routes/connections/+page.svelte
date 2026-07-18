<script lang="ts">
import { getErrorMessage } from "$/lib/api/client";
import {
  deleteConnection,
  listConnections,
  listProviders,
  type ConnectionResponse,
  type ProviderResponse,
} from "$/lib/api/generated/client";
import Button from "$/lib/components/Button.svelte";
import Notice from "$/lib/components/Notice.svelte";
import ConnectionForm from "$/routes/connections/ConnectionForm.svelte";
import { onMount } from "svelte";

let connections = $state.raw<ConnectionResponse[]>();
let providers = $state.raw<ProviderResponse[]>([]);
let adding = $state("");
let editing = $state("");
let error = $state("");

onMount(refresh);

async function refresh() {
  error = "";
  try {
    [connections, providers] = await Promise.all([listConnections(), listProviders()]);
  } catch (cause) {
    error = getErrorMessage(cause, "The connections could not be loaded");
  }
}

async function remove({ id, displayName }: ConnectionResponse) {
  if (!confirm(`Remove ${displayName}? Its settings are deleted too.`)) return;
  try {
    await deleteConnection(id);
    await refresh();
  } catch (cause) {
    error = getErrorMessage(cause, "The connection could not be removed");
  }
}

async function saved() {
  adding = "";
  editing = "";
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
      <li class="px-4 py-3">
        <div class="flex items-center gap-2">
          <span class="flex-1">{connection.displayName} <span class="text-muted">{connection.providerId}</span></span>
          <Button
            aria-label={`Edit ${connection.displayName}`}
            aria-expanded={editing === connection.id}
            onclick={() => (editing = editing === connection.id ? "" : connection.id)}>Edit</Button
          >
          <Button
            aria-label={`Remove ${connection.displayName}`}
            onclick={() => remove(connection)}>Remove</Button
          >
        </div>
        {#if editing === connection.id}
          <div class="mt-3">
            <ConnectionForm
              provider={connection.providerId}
              {connection}
              onsaved={saved}
            />
          </div>
        {/if}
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
        onsaved={saved}
      />{/if}
  {/key}
{:else if !error}
  <p class="text-muted">Loading&hellip;</p>
{/if}
