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
import { describe } from "$/lib/fields";
import { runStatus, writeStatus } from "$/lib/runs";
import type { PageProps as Props } from "$/routes/synchronization/[run]/$types";
import { Button, Checkbox, LoadingState, Notice, PageFrame, Panel, SectionHeading } from "@trakkin/svelte";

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

<PageFrame
  title={run?.policyName ?? "Run"}
  documentTitle="Synchronization"
>
  {#snippet actions()}
    {#if run?.status === "awaiting_review"}
      <Button
        variant="primary"
        disabled={!run.changes}
        onclick={() => update(() => applyRun(params.run))}>Apply {run.changes}</Button
      >
    {/if}
    {#if run && !run.finishedAt}
      <Button onclick={() => update(() => cancelRun(params.run))}>Cancel</Button>
    {/if}
  {/snippet}

  {#if error}<Notice banner>{error}</Notice>{/if}
  {#if run}
    {#if run.error}<Notice banner>{run.error}</Notice>{/if}
    <div class="page-gutter grid min-h-0 flex-1 content-start gap-6 overflow-y-auto py-4">
      <p class="text-text-muted">
        {run.source.name} &rarr; {run.destination.name}<br />
        {runStatus[run.status]}{working ? "\u2026" : ""}, started {new Date(run.createdAt).toLocaleString()}
        {#if run.status === "completed" && !writes.length}<br />Both libraries agree.{/if}
      </p>
      {#if writes.length}
        <section>
          <SectionHeading class="mb-2">Changes</SectionHeading>
          <Panel>
            <ul class="divide-y divide-border-subtle">
              {#each writes as write (write.id)}
                <li class="px-4 py-3">
                  <div class="flex flex-wrap items-baseline justify-between gap-3">
                    <span>
                      Set
                      {#if write.ancestors.length}<span class="text-text-muted">{write.ancestors.join(" / ")} /</span
                        >{/if}
                      <strong class="font-medium">{write.destination.title}</strong> to
                      {write.fields.map(describe).join(", ")}
                      <span class="text-text-muted">{origin(write)}</span>
                    </span>
                    {#if run.status === "awaiting_review"}
                      <Checkbox
                        aria-label={`Include ${write.destination.title}`}
                        checked={write.status === "review"}
                        onCheckedChange={(include) => review(write.id, include === true)}
                      />
                    {:else}
                      <span class="text-text-muted">{writeStatus[write.status]}</span>
                    {/if}
                  </div>
                  {#if write.error}<p class="text-danger">{write.error}</p>{/if}
                </li>
              {/each}
            </ul>
          </Panel>
        </section>
      {/if}
      {#if unmatched.length}
        <section>
          <SectionHeading class="mb-2">Without a match</SectionHeading>
          <Panel>
            <ul class="divide-y divide-border-subtle">
              {#each unmatched as { key, title, count } (key)}
                <li class="px-4 py-3">
                  {title}
                  {#if count > 1}<span class="text-text-muted">{count} items</span>{/if}
                </li>
              {/each}
            </ul>
          </Panel>
        </section>
      {/if}
    </div>
  {:else if !error}
    <LoadingState />
  {/if}
</PageFrame>
