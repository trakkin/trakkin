<script lang="ts">
import { resolve } from "$app/paths";
import { Button } from "@trakkin/svelte";
import { SvelteSet } from "svelte/reactivity";
import { catalogHref } from "#/lib/api/catalog.ts";
import { findingItems, type Finding, type FindingItem, type Policy } from "#/lib/api/generated/client.ts";
import { mappingHref } from "#/lib/api/mappings.ts";
import { PagedResults } from "#/lib/api/paged-results.svelte.ts";
import type { SourceDirectory } from "#/lib/api/source-directory.ts";
import ResultsFooter from "#/lib/components/ResultsFooter.svelte";
import { isSimpleReference } from "#/lib/presentation/synchronization.ts";
import { currentUser } from "#/lib/state/session.ts";
import FindingItemActions from "#/routes/synchronization/FindingItemActions.svelte";
import FindingMapping from "#/routes/synchronization/FindingMapping.svelte";

type Props = {
  id: string;
  finding: Finding;
  directory: SourceDirectory;
  policy?: Policy;
  onedit: (policy: Policy) => void;
};

let { id, finding, directory, policy, onedit }: Props = $props();
const results = new PagedResults<FindingItem, number>("Could not load affected items.");
let mapping = $state.raw<FindingItem>();
const mapped = new SvelteSet<number>();
const library = $derived(directory.sources.find(({ source }) => source.id === finding.sourceId));
const destinations = $derived(
  directory.sources.filter(
    ({ source }) =>
      source.id !== finding.sourceId && (!policy || policy.draft.request.destinations.includes(source.id)),
  ),
);
const editPolicy = new Set<Finding["kind"]>([
  "progress_gap",
  "safeguard",
  "entry_creation_disabled",
  "unsupported_field",
  "history_unsupported",
]);

$effect(() => {
  const findingId = finding.id;
  results.start((cursor, signal) => findingItems(findingId, { cursor }, { signal }));
});
</script>

<div
  {id}
  class="space-y-3 border-t border-border-subtle px-3.5 py-3 sm:px-4"
>
  {#if finding.kind === "no_destination_match" && $currentUser?.admin}
    <div class="flex flex-wrap items-center justify-between gap-x-4 gap-y-1">
      <p class="min-w-0 flex-[1_1_15rem] text-meta text-text-muted">
        Match an item below to a title in the destination library, or check your mapping sources.
      </p>
      <Button
        size="sm"
        variant="secondary"
        href={resolve("mappings/sources")}
      >
        Mapping sources
      </Button>
    </div>
  {:else if policy && editPolicy.has(finding.kind)}
    {#if finding.kind === "entry_creation_disabled"}
      <p class="text-meta text-text-muted">
        This policy only updates titles that are already in the destination. To add these, turn on Create missing
        entries.
      </p>
    {/if}
    <Button
      size="sm"
      variant="secondary"
      onclick={() => onedit(policy)}
    >
      Edit policy
    </Button>
  {:else if finding.kind === "destination_unavailable" || finding.kind === "lookup_failed"}
    <Button
      size="sm"
      variant="secondary"
      href={resolve("integrations/connections")}
    >
      Manage connections
    </Button>
  {:else if finding.kind === "mapping_diagnostic"}
    <p class="text-meta text-text-muted">
      Fix the conflicting references in Mappings before you preview again. Approving a run can't override a conflict.
    </p>
    <Button
      size="sm"
      variant="secondary"
      href={resolve("mappings")}
    >
      Review mappings
    </Button>
  {/if}

  <FindingMapping
    bind:item={mapping}
    sourceId={finding.sourceId}
    {destinations}
    onsave={({ position }) => mapped.add(position)}
  />

  {#if results.items.length}
    <div>
      <div class="flex items-baseline justify-between gap-2 border-b border-border-subtle pb-2">
        <h3
          id={`${id}-heading`}
          class="text-label font-medium text-text-secondary"
        >
          Finding details
        </h3>
        <p class="text-meta tabular-nums text-text-muted">
          {results.items.length.toLocaleString()} of {finding.count.toLocaleString()}
        </p>
      </div>
      <ul
        aria-labelledby={`${id}-heading`}
        class="divide-y divide-border-subtle"
      >
        {#each results.items as item (item.position)}
          {const itemUrl = $derived(
            library && item.itemKey ? catalogHref(library.connection.id, library.source.id, item.itemKey) : undefined,
          )}
          {const mappingUrl = $derived(
            finding.kind === "no_destination_match" && item.reference
              ? mappingHref({ endpoint: item.reference })
              : undefined,
          )}
          {const title = $derived(item.title || item.detail || item.reference || item.itemKey || "Untitled finding")}
          <li class="space-y-2 py-2.5">
            <div class="grid grid-cols-[minmax(0,1fr)_auto] items-center gap-x-2.5">
              <p class="wrap-anywhere text-label font-medium">{title}</p>
              {#if itemUrl || mappingUrl}
                <div class="col-start-2 flex items-center gap-1">
                  {#if $currentUser?.admin && destinations.length && mappingUrl && item.reference && isSimpleReference(item.reference)}
                    <Button
                      size="sm"
                      variant="secondary"
                      onclick={() => (mapping = item)}
                    >
                      Map item
                    </Button>
                  {/if}
                  <FindingItemActions
                    {itemUrl}
                    {mappingUrl}
                    {title}
                  />
                </div>
              {/if}
              {#if item.detail && item.detail !== title}
                <p class="col-span-full wrap-anywhere text-meta text-text-muted">{item.detail}</p>
              {:else if item.reference && item.reference !== title}
                <p class="col-span-full wrap-anywhere font-mono text-meta text-text-muted">{item.reference}</p>
              {/if}
            </div>
            {#if mapped.has(item.position)}
              <p
                role="status"
                class="text-label text-success"
              >
                Mapping saved. Preview the policy again to check the match.
              </p>
            {/if}
          </li>
        {/each}
      </ul>
    </div>
  {:else if !results.error && !results.loading}
    <p class="text-meta text-text-muted">No details were recorded for this group.</p>
  {/if}
  <ResultsFooter
    {results}
    loadingLabel="Loading details&hellip;"
    moreLabel="Load more items"
  />
</div>
