<script lang="ts">
import ArrowUpRight from "@lucide/svelte/icons/arrow-up-right";
import ChevronDown from "@lucide/svelte/icons/chevron-down";
import ListChecks from "@lucide/svelte/icons/list-checks";
import { Button, Chip, EmptyState } from "@trakkin/svelte";
import { countLabel } from "@trakkin/svelte/format";
import { findings, type Finding, type Policy } from "#/lib/api/generated/client.ts";
import { PagedResults } from "#/lib/api/paged-results.svelte.ts";
import type { SourceDirectory } from "#/lib/api/source-directory.ts";
import ResultsFooter from "#/lib/components/ResultsFooter.svelte";
import { formatInstant } from "#/lib/presentation/format.ts";
import { findingLabels } from "#/lib/presentation/synchronization.ts";
import FindingGroupDetails from "#/routes/synchronization/FindingGroupDetails.svelte";

type Props = {
  runId?: string;
  revision?: number;
  directory: SourceDirectory;
  policies: Policy[];
  onopen?: (id: string) => void;
  onedit: (policy: Policy) => void;
};

let { runId, revision = 0, directory, policies, onopen, onedit }: Props = $props();
const results = new PagedResults<Finding, string>("Could not load findings.");
const names = $derived(
  new Map([...directory.sources, ...directory.unavailable].map(({ source }) => [source.id, source.displayName])),
);
let open = $state<string>();
const id = $props.id();

$effect(() => {
  void revision;
  const id = runId;
  results.start(
    async (cursor, signal) => {
      const { groups: items, nextCursor } = await findings({ runId: id, cursor }, { signal });
      return { items, nextCursor };
    },
    id ? undefined : () => (open ? undefined : 15_000),
  );
});
</script>

<section
  aria-label={runId ? "Run findings" : "Latest findings"}
  class="min-w-0 space-y-2.5"
>
  {#if results.items.length}
    <ul
      aria-label="Finding groups"
      class="divide-y divide-border-subtle rounded-panel border border-border-subtle"
    >
      {#each results.items as finding (finding.id)}
        {const expanded = $derived(open === finding.id)}
        {const detailsId = $derived(`${id}-${finding.id}`)}
        <li class="min-w-0">
          <div class="flex items-center gap-1 px-1 py-1">
            <button
              type="button"
              aria-expanded={expanded}
              aria-controls={expanded ? detailsId : undefined}
              onclick={() => (open = expanded ? undefined : finding.id)}
              class="flex min-w-0 flex-1 items-center justify-between gap-2 rounded-control px-2 py-2 text-left outline-none hover:bg-surface-raised focus-visible:ring-2 focus-visible:ring-accent/50 sm:gap-3 sm:px-3"
            >
              <span class="min-w-0">
                <span class="block wrap-anywhere text-label font-semibold">{findingLabels[finding.kind]}</span>
                {#if finding.sourceId || !runId}
                  <span class="mt-0.5 block wrap-anywhere text-meta text-text-muted">
                    {[
                      finding.sourceId ? (names.get(finding.sourceId) ?? "Unavailable library") : undefined,
                      !runId ? finding.runName : undefined,
                      !runId ? formatInstant(finding.createdAt) : undefined,
                    ]
                      .filter(Boolean)
                      .join(" \u00b7 ")}
                  </span>
                {/if}
              </span>
              <span class="flex shrink-0 items-center gap-2">
                <Chip
                  tone={finding.kind === "planning_failed" || finding.kind === "destination_unavailable"
                    ? "danger"
                    : "warning"}
                >
                  {countLabel(finding.count, finding.kind === "no_destination_match" ? "item" : "finding")}
                </Chip>
                <ChevronDown
                  size={14}
                  class={["text-text-muted", expanded && "rotate-180"]}
                  aria-hidden="true"
                />
              </span>
            </button>
            {#if onopen}
              <Button
                size="sm"
                variant="ghost"
                aria-label="Open run"
                onclick={() => onopen?.(finding.runId)}
              >
                <span class="hidden sm:inline">Open run</span>
                <ArrowUpRight
                  size={14}
                  aria-hidden="true"
                />
              </Button>
            {/if}
          </div>
          {#if expanded}
            <FindingGroupDetails
              id={detailsId}
              {finding}
              {directory}
              policy={policies.find((policy) => policy.id === finding.policyId)}
              {onedit}
            />
          {/if}
        </li>
      {/each}
    </ul>
  {:else if !results.loading && !results.error}
    <EmptyState
      compact={!!runId}
      icon={ListChecks}
      title={runId ? "No findings in this run" : "No findings in the latest runs"}
    />
  {/if}
  <ResultsFooter
    {results}
    loadingLabel="Loading findings&hellip;"
    moreLabel="Load more groups"
  />
</section>
