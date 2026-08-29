<script lang="ts">
import { getErrorMessage } from "$/lib/api/client";
import { listConnections, listRuns, listSources, startRun, type RunResponse } from "$/lib/api/generated/client";
import { runStatus } from "$/lib/runs";
import LibrarySelect, { type Option } from "$/routes/synchronization/LibrarySelect.svelte";
import { goto } from "$app/navigation";
import { resolve } from "$app/paths";
import { Button, Notice, PageFrame, Panel, SectionHeading } from "@trakkin/svelte";
import { onMount } from "svelte";

let options = $state.raw<Option[]>([]);
let runs = $state.raw<RunResponse[]>();
let source = $state("");
let destination = $state("");
let busy = $state(false);
let error = $state("");

onMount(async () => {
  try {
    [options, runs] = await Promise.all([loadOptions(), listRuns()]);
  } catch (cause) {
    error = getErrorMessage(cause, "The libraries could not be loaded");
  }
});

async function loadOptions() {
  const connections = await listConnections();
  const sources = await Promise.all(connections.map(({ id }) => listSources(id).catch(() => [])));
  return connections.flatMap(({ displayName }, index) =>
    sources[index].map((source) => ({
      label: `${displayName} \u00b7 ${source.displayName}`,
      source: source.id,
    })),
  );
}

async function compare() {
  busy = true;
  error = "";
  try {
    const run = await startRun({ source, destination });
    await goto(resolve("/synchronization/[run]", { run: run.id }));
  } catch (cause) {
    error = getErrorMessage(cause, "The libraries could not be compared");
  } finally {
    busy = false;
  }
}

function summary({ changes, applied, failed }: RunResponse) {
  if (!changes) return "No changes";
  return [`${applied} of ${changes} written`, failed && `${failed} failed`].filter(Boolean).join(", ");
}
</script>

<PageFrame title="Synchronization">
  {#if error}<Notice banner>{error}</Notice>{/if}
  <div class="page-gutter grid min-h-0 flex-1 content-start gap-6 overflow-y-auto py-4">
    <div class="flex flex-wrap items-end gap-3">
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
        variant="primary"
        loading={busy}
        disabled={!source || !destination || source === destination}
        onclick={compare}>Compare</Button
      >
    </div>

    {#if runs?.length}
      <section>
        <SectionHeading class="mb-2">Runs</SectionHeading>
        <Panel>
          <ul class="divide-y divide-border-subtle">
            {#each runs as run (run.id)}
              <li class="flex flex-wrap items-baseline justify-between gap-3 px-4 py-3">
                <a
                  href={resolve("/synchronization/[run]", { run: run.id })}
                  class="hover:text-accent">{run.source.name} &rarr; {run.destination.name}</a
                >
                <span class="text-text-muted">
                  {runStatus[run.status]}{run.status === "completed" ? `. ${summary(run)}` : ""}
                  <time
                    datetime={run.createdAt}
                    class="ml-3">{new Date(run.createdAt).toLocaleString()}</time
                  >
                </span>
              </li>
            {/each}
          </ul>
        </Panel>
      </section>
    {/if}
  </div>
</PageFrame>
