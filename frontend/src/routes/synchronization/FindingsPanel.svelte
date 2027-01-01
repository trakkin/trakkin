<script lang="ts">
import ArrowUpRight from "@lucide/svelte/icons/arrow-up-right";
import ChevronRight from "@lucide/svelte/icons/chevron-right";
import CircleAlert from "@lucide/svelte/icons/circle-alert";
import Info from "@lucide/svelte/icons/info";
import ListChecks from "@lucide/svelte/icons/list-checks";
import SkipForward from "@lucide/svelte/icons/skip-forward";
import { Button, EmptyState, Panel } from "@trakkin/svelte";
import { countLabel, formatTimestamp, joined } from "@trakkin/svelte/format";
import { listFindings, type Finding, type Policy } from "#/lib/api/generated/client.ts";
import type { LibraryDirectory } from "#/lib/api/library-directory.ts";
import ResultsFooter from "#/lib/components/ResultsFooter.svelte";
import { libraryName } from "#/lib/presentation/connections.ts";
import { findingLabels } from "#/lib/presentation/synchronization.ts";
import { PagedResults } from "#/lib/state/paged-results.svelte.ts";
import FindingGroupDetails from "#/routes/synchronization/FindingGroupDetails.svelte";

type Props = {
  runId?: string;
  revision?: number;
  directory: LibraryDirectory;
  policies: Policy[];
  onopen?: (id: string) => void;
  onedit: (policy: Policy) => void;
};

let { runId, revision = 0, directory, policies, onopen, onedit }: Props = $props();

const categories = [
  { label: "Needs attention", icon: CircleAlert, tone: "text-warning" },
  { label: "Skipped", icon: SkipForward, tone: "text-text-secondary" },
  { label: "For information", icon: Info, tone: "text-text-secondary" },
] as const;

const category: Record<Finding["kind"], (typeof categories)[number]["label"]> = {
  no_destination_match: "Needs attention",
  conflict: "Needs attention",
  destination_unavailable: "Needs attention",
  lookup_failed: "Needs attention",
  mapping_diagnostic: "Needs attention",
  identifier_conflict: "Needs attention",
  planning_failed: "Needs attention",
  unsupported_direction: "Skipped",
  safeguard: "Skipped",
  entry_creation_disabled: "Skipped",
  unsupported_field: "Skipped",
  history_unsupported: "Skipped",
  locked: "For information",
  progress_gap: "For information",
  precedence_fallback: "For information",
};

const id = $props.id();
const results = new PagedResults<Finding, string>("Couldn't load findings.");
let open = $state<string>();

$effect(() => {
  void revision;
  const id = runId;
  results.start(
    async (cursor, signal) => {
      const { groups: items, nextCursor } = await listFindings({ runId: id, cursor }, { signal });
      return { items, nextCursor };
    },
    id ? undefined : () => (open ? undefined : 15_000),
  );
});
</script>

<section
  aria-label={runId ? "Run findings" : "Latest findings"}
  class="min-w-0 space-y-5"
>
  {#if results.items.length}
    {#each categories as group (group.label)}
      {const items = $derived(results.items.filter((item) => category[item.kind] === group.label))}
      {#if items.length}
        <div class="space-y-2">
          <h3 class="flex items-center gap-2 text-label font-semibold">
            <group.icon
              size={15}
              class={group.tone}
              aria-hidden="true"
            />
            {group.label}
          </h3>
          <Panel>
            <ul
              aria-label={group.label}
              class="divide-y divide-border-subtle"
            >
              {#each items as finding (finding.id)}
                {const expanded = $derived(open === finding.id)}
                {const detailsId = $derived(`${id}-${finding.id}`)}
                <li class={["min-w-0", expanded && "bg-surface-raised/50"]}>
                  <div class="flex items-center gap-1 px-1 py-1">
                    <button
                      type="button"
                      aria-expanded={expanded}
                      aria-controls={expanded ? detailsId : undefined}
                      onclick={() => (open = expanded ? undefined : finding.id)}
                      class="interactive-row flex min-w-0 flex-1 cursor-pointer items-center justify-between gap-2 rounded-control px-2 py-2 text-left outline-none focus-visible:ring-2 focus-visible:ring-accent sm:gap-3"
                    >
                      <span class="min-w-0">
                        <span class="block wrap-anywhere text-label font-semibold">{findingLabels[finding.kind]}</span>
                        {#if finding.libraryId || !runId}
                          <span class="mt-0.5 block wrap-anywhere text-meta text-text-muted">
                            {joined(
                              finding.libraryId && libraryName(directory.byId.get(finding.libraryId)),
                              !runId && finding.runName,
                              !runId && formatTimestamp(finding.createdAt),
                            )}
                          </span>
                        {/if}
                      </span>
                      <span class="flex shrink-0 items-center gap-2">
                        <span
                          class="rounded-control bg-surface-raised px-2 py-0.5 text-meta text-text-secondary tabular-nums"
                        >
                          {countLabel(finding.count, finding.kind === "no_destination_match" ? "item" : "finding")}
                        </span>
                        <ChevronRight
                          size={14}
                          class={["text-text-muted transition-transform", expanded && "rotate-90"]}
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
          </Panel>
        </div>
      {/if}
    {/each}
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
