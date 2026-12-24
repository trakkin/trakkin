<script lang="ts">
import CalendarDays from "@lucide/svelte/icons/calendar-days";
import ChevronRight from "@lucide/svelte/icons/chevron-right";
import History from "@lucide/svelte/icons/history";
import { Chip, EmptyState, NoResults, SectionHeading, Select } from "@trakkin/svelte";
import { runs, type Policy, type Run, type RunStatus } from "#/lib/api/generated/client.ts";
import { PagedResults } from "#/lib/api/paged-results.svelte.ts";
import ResultsFooter from "#/lib/components/ResultsFooter.svelte";
import { countLabel, sentenceLabel } from "#/lib/presentation/format.ts";
import { runTone, triggerLabel } from "#/lib/presentation/synchronization.ts";

type Props = { policies: Policy[]; revision: number; onopen: (id: string) => void };

let { policies, revision, onopen }: Props = $props();
let policy = $state("");
let status = $state("");
const history = new PagedResults<Run, string>("Could not load runs.");
const days = $derived.by(() => {
  const result = new Map<string, Run[]>();
  for (const run of history.items) {
    const day = new Date(run.createdAt).toLocaleDateString(undefined, { dateStyle: "medium" });
    const entries = result.get(day);
    if (entries) entries.push(run);
    else result.set(day, [run]);
  }
  return [...result];
});

$effect(() => {
  void revision;
  const policyId = policy || undefined;
  const selectedStatus = (status || undefined) as RunStatus | undefined;
  history.start(async (cursor, signal) => {
    const { runs: items, nextCursor } = await runs({ policyId, status: selectedStatus, cursor }, { signal });
    return { items, nextCursor };
  });
});
</script>

<section
  aria-label="Run history"
  class="min-w-0 space-y-4"
>
  <div class="flex flex-wrap gap-2">
    {#if policies.length}<Select
        ariaLabel="Filter runs by policy"
        class="min-w-0 flex-1 sm:w-48 sm:flex-none"
        bind:value={policy}
        items={[
          { value: "", label: "All policies" },
          ...policies.map(({ id, draft }) => ({ value: id, label: draft.name })),
        ]}
      />{/if}
    <Select
      ariaLabel="Filter runs by status"
      class="min-w-0 flex-1 sm:w-40 sm:flex-none"
      bind:value={status}
      items={[
        { value: "", label: "All statuses" },
        { value: "awaiting_review", label: "Awaiting review" },
        { value: "failed", label: "Failed" },
      ]}
    />
  </div>
  {#each days as [day, entries] (day)}
    <section
      aria-label={day}
      class="space-y-1.5"
    >
      <SectionHeading
        level={3}
        icon={CalendarDays}
      >
        {day}
      </SectionHeading>
      <div
        class="divide-y divide-border-subtle overflow-hidden rounded-panel border border-border-subtle bg-surface-panel"
      >
        {#each entries as run (run.id)}
          <button
            type="button"
            onclick={() => onopen(run.id)}
            class="interactive-row grid w-full min-w-0 cursor-pointer grid-cols-[minmax(0,1fr)_auto] items-center gap-x-3 gap-y-1 px-3 py-2.5 text-left outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-accent md:grid-cols-[minmax(0,1fr)_auto_auto]"
          >
            <span class="min-w-0 wrap-anywhere text-label font-medium">
              <span class="control-group flex-wrap">
                {run.name}<Chip
                  size="inline"
                  tone={runTone(run.status)}
                  status
                >
                  {sentenceLabel(run.status)}
                </Chip>
              </span>
              <span class="mt-1 block text-meta font-normal text-text-muted">
                {new Date(run.createdAt).toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" })} &middot;
                {triggerLabel(run.trigger)}
              </span>
            </span>
            {#if !["queued", "planning"].includes(run.status)}
              <span class="col-start-1 flex flex-wrap gap-x-3 text-meta text-text-muted md:col-start-2">
                <span>{run.writeCount ? countLabel(run.writeCount, "change") : "No changes"}</span>
                {#if run.findingCount}<span>{countLabel(run.findingCount, "finding")}</span>{/if}
              </span>
            {/if}
            <ChevronRight
              size={14}
              class="col-start-2 row-start-1 text-text-muted md:col-start-3"
              aria-hidden="true"
            />
          </button>
        {/each}
      </div>
    </section>
  {:else}
    {#if !history.loading && !history.error}
      {#if status || policy}
        <NoResults
          title="No matching runs"
          onclear={() => {
            status = "";
            policy = "";
          }}
        />
      {:else}
        <EmptyState
          icon={History}
          title="No runs yet"
          description="Preview a policy to see what it would change before you sync."
        />
      {/if}
    {/if}
  {/each}
  <ResultsFooter
    results={history}
    loadingLabel="Loading runs&hellip;"
    moreLabel="Load older runs"
  />
</section>
