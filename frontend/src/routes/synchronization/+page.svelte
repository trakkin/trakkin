<script lang="ts">
import { getErrorMessage } from "$/lib/api/client";
import {
  listConnections,
  listSources,
  previewSync,
  runSync,
  type PlanResponse,
  type Route,
  type RunResponse,
} from "$/lib/api/generated/client";
import Button from "$/lib/components/Button.svelte";
import Notice from "$/lib/components/Notice.svelte";
import Changes from "$/routes/synchronization/Changes.svelte";
import LibrarySelect, { type Option } from "$/routes/synchronization/LibrarySelect.svelte";
import { onMount } from "svelte";

let options = $state.raw<Option[]>([]);
let source = $state("");
let destination = $state("");
let plan = $state.raw<PlanResponse>();
let run = $state.raw<RunResponse>();
let busy = $state(false);
let error = $state("");

onMount(async () => {
  try {
    options = await loadOptions();
  } catch (cause) {
    error = getErrorMessage(cause, "The libraries could not be loaded");
  }
});

async function loadOptions() {
  const connections = await listConnections();
  const sources = await Promise.all(connections.map(({ id }) => listSources(id).catch(() => [])));
  return connections.flatMap(({ id, displayName }, index) =>
    sources[index].map((source) => ({
      label: `${displayName} \u00b7 ${source.displayName}`,
      source: source.id,
    })),
  );
}

async function start(action: (route: Route) => Promise<void>) {
  if (!source || !destination) return;
  busy = true;
  error = "";
  plan = undefined;
  run = undefined;
  try {
    await action({ source, destination });
  } catch (cause) {
    error = getErrorMessage(cause, "The synchronization failed");
  } finally {
    busy = false;
  }
}

const preview = () => start(async (route) => void (plan = await previewSync(route)));
const apply = () => start(async (route) => void (run = await runSync(route)));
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
    onclick={preview}>{busy ? "Working\u2026" : "Preview"}</Button
  >
</div>

{#if error}<Notice>{error}</Notice>{/if}
{#if plan}
  <Changes
    title="Changes"
    changes={plan.changes}
    unmatched={plan.unmatched}
  >
    {#if plan.changes.length}<Button onclick={apply}>Apply</Button>{/if}
  </Changes>
{:else if run}
  <Changes
    title="Result"
    changes={run.writes}
    unmatched={run.unmatched}
  />
{/if}
