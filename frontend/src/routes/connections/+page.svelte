<script lang="ts">
import { getErrorMessage } from "$/lib/api/client";
import {
  createConnection,
  deleteConnection,
  listConnections,
  listProviders,
  type ConnectionResponse,
  type ProviderResponse,
} from "$/lib/api/generated/client";
import ConnectionForm from "$/routes/connections/ConnectionForm.svelte";
import { Button, LoadingState, Notice, PageFrame, Panel, SectionHeading } from "@trakkin/svelte";
import { onMount } from "svelte";

let connections = $state.raw<ConnectionResponse[]>();
let providers = $state.raw<ProviderResponse[]>([]);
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

async function add(providerId: string) {
  try {
    const { id } = await createConnection({ providerId, displayName: providerId, settings: {}, secrets: {} });
    await refresh();
    editing = id;
  } catch (cause) {
    error = getErrorMessage(cause, "The connection could not be added");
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
  editing = "";
  await refresh();
}
</script>

<PageFrame title="Connections">
  {#if error}<Notice banner>{error}</Notice>{/if}
  {#if connections}
    <div class="page-gutter grid min-h-0 flex-1 content-start gap-6 overflow-y-auto py-4">
      <Panel>
        <ul class="divide-y divide-border-subtle">
          {#each connections as connection (connection.id)}
            <li class="px-4 py-3">
              <div class="flex items-center gap-2">
                <span class="flex-1"
                  >{connection.displayName} <span class="text-text-muted">{connection.providerId}</span></span
                >
                <Button
                  size="sm"
                  aria-label={`Edit ${connection.displayName}`}
                  aria-expanded={editing === connection.id}
                  onclick={() => (editing = editing === connection.id ? "" : connection.id)}>Edit</Button
                >
                <Button
                  size="sm"
                  variant="danger"
                  aria-label={`Remove ${connection.displayName}`}
                  onclick={() => remove(connection)}>Remove</Button
                >
              </div>
              {#if editing === connection.id}
                <div class="mt-3">
                  <ConnectionForm
                    {connection}
                    onsaved={saved}
                  />
                </div>
              {/if}
            </li>
          {:else}
            <li class="px-4 py-3 text-text-muted">Nothing is connected yet.</li>
          {/each}
        </ul>
      </Panel>

      <section class="grid gap-3">
        <SectionHeading>Add a connection</SectionHeading>
        {#if providers.length}
          <div class="flex flex-wrap gap-2">
            {#each providers as { providerId } (providerId)}
              <Button onclick={() => add(providerId)}>{providerId}</Button>
            {/each}
          </div>
        {:else}
          <p class="text-text-muted">No providers are installed.</p>
        {/if}
      </section>
    </div>
  {:else if !error}
    <LoadingState />
  {/if}
</PageFrame>
