<script lang="ts">
import { listConnections, listSources, previewSync, type Library, type Plan } from "$/lib/api";
import Button from "$/lib/components/Button.svelte";
import Notice from "$/lib/components/Notice.svelte";
import LibrarySelect, { type Option } from "$/routes/synchronization/LibrarySelect.svelte";
import { onMount } from "svelte";

let options = $state.raw<Option[]>([]);
let source = $state.raw<Library>();
let destination = $state.raw<Library>();
let plan = $state.raw<Plan>();
let busy = $state(false);
let error = $state("");

onMount(async () => {
  try {
    options = await loadOptions();
  } catch (cause) {
    error = cause instanceof Error ? cause.message : "The libraries could not be loaded";
  }
});

async function loadOptions() {
  const connections = await listConnections();
  const sources = await Promise.all(connections.map(({ id }) => listSources(id).catch(() => [])));
  return connections.flatMap(({ id, name }, index) =>
    sources[index].map((source) => ({
      label: `${name} \u00b7 ${source.name}`,
      library: { connection: id, source: source.key },
    })),
  );
}

async function preview() {
  if (!source || !destination) return;
  busy = true;
  error = "";
  plan = undefined;
  try {
    plan = await previewSync(source, destination);
  } catch (cause) {
    error = cause instanceof Error ? cause.message : "The preview failed";
  } finally {
    busy = false;
  }
}
</script>

<svelte:head>
  <title>Synchronization &middot; Trakkin</title>
</svelte:head>

<h1 class="mb-4 text-xl font-semibold">Synchronization</h1>
<div class="mb-6 flex flex-wrap items-end gap-3">
  <LibrarySelect
    label="From"
    {options}
    bind:value={source}
  />
  <LibrarySelect
    label="To"
    {options}
    bind:value={destination}
  />
  <Button
    disabled={busy || !source || !destination || source === destination}
    onclick={preview}>{busy ? "Comparing\u2026" : "Preview"}</Button
  >
</div>

{#if error}<Notice>{error}</Notice>{/if}
{#if plan}
  <h2 class="mb-2 font-medium">Changes</h2>
  <ul class="mb-6 divide-y divide-line rounded-md border border-line bg-panel">
    {#each plan.changes as { item, destination } (`${item.key} ${destination.key}`)}
      <li class="px-4 py-3">
        Mark <strong class="font-medium">{destination.title}</strong> as completed
        {#if item.title !== destination.title}<span class="text-muted">from {item.title}</span>{/if}
      </li>
    {:else}
      <li class="px-4 py-3 text-muted">Both libraries agree.</li>
    {/each}
  </ul>
  {#if plan.unmatched.length}
    <h2 class="mb-2 font-medium">Without a match</h2>
    <ul class="divide-y divide-line rounded-md border border-line bg-panel">
      {#each plan.unmatched as item (item.key)}
        <li class="flex flex-wrap items-baseline justify-between gap-3 px-4 py-3">
          {item.title}
          <span class="font-mono text-xs text-muted">{item.references.join(", ")}</span>
        </li>
      {/each}
    </ul>
  {/if}
{/if}
