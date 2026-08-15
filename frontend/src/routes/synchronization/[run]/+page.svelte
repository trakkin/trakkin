<script lang="ts">
import { getErrorMessage } from "$/lib/api/client";
import {
  applyRun,
  cancelRun,
  getRun,
  listUnmatched,
  listWrites,
  reviewWrite,
  type RunResponse,
  type Unmatched,
  type WriteResponse,
} from "$/lib/api/generated/client";
import Button from "$/lib/components/Button.svelte";
import Notice from "$/lib/components/Notice.svelte";
import { describe } from "$/lib/fields";
import { runStatus, writeStatus } from "$/lib/runs";
import type { PageProps as Props } from "$/routes/synchronization/[run]/$types";

const POLL_INTERVAL = 1000;

let { params }: Props = $props();

let run = $state.raw<RunResponse>();
let writes = $state.raw<WriteResponse[]>([]);
let unmatched = $state.raw<Unmatched[]>([]);
let error = $state("");

const working = $derived(run !== undefined && ["queued", "planning", "applying"].includes(run.status));

$effect(() => void load(params.run));

$effect(() => {
  if (!working) return;
  const timer = setInterval(() => load(params.run), POLL_INTERVAL);
  return () => clearInterval(timer);
});

async function load(id: string) {
  await update(async () => {
    const next = await getRun(id);
    [writes, unmatched] = await Promise.all([listWrites(id), listUnmatched(id)]);
    return next;
  });
}

async function update(action: () => Promise<RunResponse>) {
  try {
    run = await action();
    error = "";
  } catch (cause) {
    error = getErrorMessage(cause, "The run could not be loaded");
  }
}

async function review(id: string, include: boolean) {
  await update(async () => {
    const reviewed = await reviewWrite(params.run, id, { include });
    writes = writes.map((write) => (write.id === id ? reviewed : write));
    return getRun(params.run);
  });
}

function origin({ contributors, destination }: WriteResponse) {
  if (contributors.length > 1) return `from ${contributors.length} items`;
  const [item] = contributors;
  return item.title === destination.title ? "" : `from ${item.title}`;
}
</script>

<svelte:head>
  <title>Synchronization &middot; Trakkin</title>
</svelte:head>

{#if error}<Notice>{error}</Notice>{/if}
{#if run}
  <div class="mb-4 flex flex-wrap items-end justify-between gap-3">
    <div>
      <h1 class="text-xl font-semibold">{run.source.name} &rarr; {run.destination.name}</h1>
      <p class="text-muted">
        {runStatus[run.status]}{working ? "\u2026" : ""}, started {new Date(run.createdAt).toLocaleString()}
      </p>
    </div>
    <div class="flex gap-3">
      {#if run.status === "awaiting_review"}
        <Button
          disabled={!run.changes}
          onclick={() => update(() => applyRun(params.run))}>Apply {run.changes}</Button
        >
      {/if}
      {#if !run.finishedAt}
        <Button onclick={() => update(() => cancelRun(params.run))}>Cancel</Button>
      {/if}
    </div>
  </div>

  {#if run.error}<Notice>{run.error}</Notice>{/if}
  {#if writes.length}
    <h2 class="mb-2 font-medium">Changes</h2>
    <ul class="mb-6 divide-y divide-line rounded-md border border-line bg-panel">
      {#each writes as write (write.id)}
        <li class="px-4 py-3">
          <div class="flex flex-wrap items-baseline justify-between gap-3">
            <span>
              Set
              {#if write.ancestors.length}<span class="text-muted">{write.ancestors.join(" / ")} /</span>{/if}
              <strong class="font-medium">{write.destination.title}</strong> to
              {write.fields.map(describe).join(", ")}
              <span class="text-muted">{origin(write)}</span>
            </span>
            {#if run.status === "awaiting_review"}
              <label class="flex items-center gap-2 text-muted">
                <input
                  type="checkbox"
                  checked={write.status === "review"}
                  onchange={({ currentTarget }) => review(write.id, currentTarget.checked)}
                  class="accent-accent"
                />
                Include
              </label>
            {:else}
              <span class="text-muted">{writeStatus[write.status]}</span>
            {/if}
          </div>
          {#if write.error}<p class="text-danger">{write.error}</p>{/if}
        </li>
      {/each}
    </ul>
  {:else if run.status === "completed"}
    <p class="mb-6 text-muted">Both libraries agree.</p>
  {/if}
  {#if unmatched.length}
    <h2 class="mb-2 font-medium">Without a match</h2>
    <ul class="divide-y divide-line rounded-md border border-line bg-panel">
      {#each unmatched as { key, title, count } (key)}
        <li class="px-4 py-3">
          {title}
          {#if count > 1}<span class="text-muted">{count} items</span>{/if}
        </li>
      {/each}
    </ul>
  {/if}
{/if}
