<script lang="ts">
import { getErrorMessage } from "$/lib/api/client";
import { discoverSources, listSources, type ConnectionResponse } from "$/lib/api/generated/client";
import { resolve } from "$app/paths";
import { LoadingState, Notice, Panel, RefreshButton, SectionHeading } from "@trakkin/svelte";
import { untrack } from "svelte";

type Props = {
  connection: ConnectionResponse;
};

let { connection }: Props = $props();

let sources = $state.raw(untrack(() => listSources(connection.id)));
let busy = $state(false);

async function refresh() {
  busy = true;
  sources = discoverSources(connection.id);
  await sources.catch(() => {});
  busy = false;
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
{#await sources}
  <LoadingState inline />
{:then sources}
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
        <li class="px-4 py-3 text-text-muted">This account has no libraries.</li>
      {/each}
    </ul>
  </Panel>
{:catch error}
  <Notice>{getErrorMessage(error, "The libraries could not be loaded")}</Notice>
{/await}
