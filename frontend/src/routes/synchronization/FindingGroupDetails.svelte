<script lang="ts">
import { catalogHref } from "$/lib/api/catalog";
import { findingItems, type Finding, type FindingItem, type Policy } from "$/lib/api/generated/client";
import { mappingHref } from "$/lib/api/mappings";
import { PagedResults } from "$/lib/api/paged-results.svelte";
import type { SourceDirectory } from "$/lib/api/source-directory";
import ResultsFooter from "$/lib/components/ResultsFooter.svelte";
import FindingItemActions from "$/routes/synchronization/FindingItemActions.svelte";
import { resolve } from "$app/paths";
import { Button } from "@trakkin/svelte";

type Props = {
  id: string;
  finding: Finding;
  directory: SourceDirectory;
  policy?: Policy;
  onedit: (policy: Policy) => void;
};

let { id, finding, directory, policy, onedit }: Props = $props();
const results = new PagedResults<FindingItem, number>("Could not load affected items.");
const library = $derived(directory.sources.find(({ source }) => source.id === finding.sourceId));
const libraryUrl = $derived(library && catalogHref(library.connection.id, library.source.id));
const editPolicy = new Set<Finding["kind"]>([
  "progress_gap",
  "safeguard",
  "entry_creation_disabled",
  "unsupported_field",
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
  {#if finding.kind === "no_destination_match"}
    <div class="flex flex-wrap items-center justify-between gap-x-4 gap-y-1">
      <p class="min-w-0 flex-[1_1_15rem] text-meta text-text-muted">
        No mapping links these items to a title in the destination library. Check your mapping sources.
      </p>
      <Button
        size="sm"
        variant="secondary"
        href={resolve("/mappings/sources")}>Mapping sources</Button
      >
    </div>
  {:else if policy && editPolicy.has(finding.kind)}
    <Button
      size="sm"
      variant="secondary"
      onclick={() => onedit(policy)}>Edit policy</Button
    >
  {:else if finding.kind === "destination_unavailable" || finding.kind === "lookup_failed"}
    <Button
      size="sm"
      variant="secondary"
      href={resolve("/integrations/connections")}>Manage connections</Button
    >
  {:else if finding.kind === "mapping_diagnostic"}
    <p class="text-meta text-text-muted">
      Mappings contradict each other for these items. Approving a run can't override a conflict.
    </p>
    <Button
      size="sm"
      variant="secondary"
      href={resolve("/mappings")}>Review mappings</Button
    >
  {/if}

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
          {@const mappingUrl =
            finding.kind === "no_destination_match" && item.reference ? mappingHref(item.reference) : undefined}
          {@const title = item.title || item.detail || item.reference || item.itemKey || "Untitled finding"}
          <li class="py-2.5">
            <div class="grid grid-cols-[minmax(0,1fr)_auto] items-center gap-x-2.5">
              <p class="wrap-anywhere text-label font-medium">{title}</p>
              {#if libraryUrl || mappingUrl}
                <FindingItemActions
                  {libraryUrl}
                  {mappingUrl}
                  {title}
                />
              {/if}
              {#if item.detail && item.detail !== title}
                <p class="col-span-full wrap-anywhere text-meta text-text-muted">{item.detail}</p>
              {:else if item.reference && item.reference !== title}
                <p class="col-span-full wrap-anywhere font-mono text-meta text-text-muted">{item.reference}</p>
              {/if}
            </div>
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
