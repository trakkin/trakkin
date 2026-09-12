<script lang="ts">
import { getErrorMessage } from "$/lib/api/client";
import {
  getSourceDiscovery,
  listConnectionSources,
  startSourceDiscovery,
  type ConnectionDirectoryResponse,
  type ConnectionDiscovery,
} from "$/lib/api/generated/client";
import { resolve } from "$app/paths";
import { Notice, Panel, RefreshButton, SectionHeading } from "@trakkin/svelte";
import { untrack } from "svelte";

type Props = {
  connection: ConnectionDirectoryResponse;
};

let { connection }: Props = $props();

let sources = $state.raw(untrack(() => connection.sources));
let busy = $state(false);
let error = $state("");

async function refresh() {
  busy = true;
  error = "";
  try {
    let discovery: ConnectionDiscovery | null = await startSourceDiscovery(connection.id);
    while (discovery && !discovery.terminal) {
      await new Promise((done) => setTimeout(done, 1000));
      discovery = await getSourceDiscovery(connection.id);
    }
    error = discovery?.error ?? "";
    sources = await listConnectionSources(connection.id);
  } catch (cause) {
    error = getErrorMessage(cause, "The libraries could not be loaded");
  } finally {
    busy = false;
  }
}
</script>

<div class="mb-2 flex items-center justify-between gap-3">
  <SectionHeading>{connection.displayName}</SectionHeading>
  <RefreshButton
    label={`Look for new libraries on ${connection.displayName}`}
    size="sm"
    {busy}
    onclick={refresh}
  />
</div>
{#if error}<Notice>{error}</Notice>{/if}
<Panel>
  <ul class="divide-y divide-border-subtle">
    {#each sources as { id, displayName } (id)}
      <li>
        <a
          href={resolve("/catalog/[source]", { source: id })}
          class="block px-4 py-3 hover:text-accent">{displayName}</a
        >
      </li>
    {:else}
      <li class="px-4 py-3 text-text-muted">No libraries found yet.</li>
    {/each}
  </ul>
</Panel>
