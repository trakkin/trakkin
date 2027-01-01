<script lang="ts">
import { resolve } from "$app/paths";
import { Button, SectionHeading } from "@trakkin/svelte";
import { SvelteSet } from "svelte/reactivity";
import { listFindingItems, type Finding, type FindingItem, type Policy } from "#/lib/api/generated/client.ts";
import type { LibraryDirectory } from "#/lib/api/library-directory.ts";
import ResultsFooter from "#/lib/components/ResultsFooter.svelte";
import { catalogHref, mappingHref } from "#/lib/presentation/links.ts";
import { isSimpleReference } from "#/lib/presentation/synchronization.ts";
import { PagedResults } from "#/lib/state/paged-results.svelte.ts";
import { currentUser } from "#/lib/state/session.ts";
import FindingItemActions from "#/routes/synchronization/FindingItemActions.svelte";
import FindingMapping from "#/routes/synchronization/FindingMapping.svelte";

type Props = {
  id: string;
  finding: Finding;
  directory: LibraryDirectory;
  policy?: Policy;
  onedit: (policy: Policy) => void;
};

let { id, finding, directory, policy, onedit }: Props = $props();

const guidance: Record<Finding["kind"], string> = {
  no_destination_match:
    "Trakkin couldn't identify these titles in the destination. Check the match before running the policy again.",
  conflict: "Sources disagree. Check the values and which source takes priority.",
  identifier_conflict: "These identifiers point to different titles. Check the item and its mappings.",
  mapping_diagnostic: "Fix conflicting mappings before you preview again. Approval can't override a conflict.",
  destination_unavailable: "Check the destination connection and whether the library is still selected.",
  lookup_failed: "Trakkin couldn't look up these titles. Check the connection and try another preview.",
  planning_failed: "Trakkin couldn't finish planning these changes. Check the details and preview again.",
  unsupported_direction: "The selected services can't transfer these values in this direction.",
  safeguard:
    "The policy held back these changes to protect existing data. Review the details before changing the policy.",
  entry_creation_disabled: "The policy only updates existing titles. Turn on Create missing entries to add these.",
  unsupported_field: "The destination can't accept these values. Other fields can still sync.",
  history_unsupported: "These libraries can't transfer this history. Progress can still sync separately.",
  progress_gap: "There are gaps in the reported progress. Check how this policy counts completed items.",
  locked: "Trakkin kept the destination values. Open the item in Catalog to review the locks.",
  precedence_fallback: "Trakkin used the policy's source order because it couldn't compare the update times.",
};

const editPolicy = new Set<Finding["kind"]>([
  "conflict",
  "unsupported_direction",
  "progress_gap",
  "safeguard",
  "entry_creation_disabled",
  "unsupported_field",
  "history_unsupported",
  "precedence_fallback",
]);
const results = new PagedResults<FindingItem, number>("Couldn't load affected items.");
const mapped = new SvelteSet<number>();
let mapping = $state.raw<FindingItem>();
const origin = $derived(directory.libraries.find(({ library }) => library.id === finding.libraryId));
const destinations = $derived(
  directory.libraries.filter(
    ({ library }) =>
      library.id !== finding.libraryId && (!policy || policy.draft.route.destinations.includes(library.id)),
  ),
);

$effect(() => {
  const findingId = finding.id;
  results.start((cursor, signal) => listFindingItems(findingId, { cursor }, { signal }));
});
</script>

<div
  {id}
  class="space-y-3 border-t border-border-subtle p-3"
>
  <div class="flex flex-wrap items-center justify-between gap-3">
    <p class="min-w-0 flex-[1_1_17rem] text-label text-text-secondary">{guidance[finding.kind]}</p>
    {#if finding.kind === "no_destination_match" && $currentUser?.admin}
      <Button
        size="sm"
        href={resolve("mappings/sources")}
      >
        Mapping sources
      </Button>
    {:else if policy && editPolicy.has(finding.kind)}
      <Button
        size="sm"
        onclick={() => onedit(policy)}
      >
        Edit policy
      </Button>
    {:else if finding.kind === "destination_unavailable" || finding.kind === "lookup_failed"}
      <Button
        size="sm"
        href={resolve("integrations/connections")}
      >
        Manage connections
      </Button>
    {:else if finding.kind === "mapping_diagnostic" || finding.kind === "identifier_conflict"}
      <Button
        size="sm"
        href={resolve("mappings")}
      >
        Review mappings
      </Button>
    {/if}
  </div>

  <FindingMapping
    bind:item={mapping}
    libraryId={finding.libraryId}
    {destinations}
    onsaved={({ position }) => mapped.add(position)}
  />

  {#if results.items.length}
    <div>
      <SectionHeading
        id={`${id}-heading`}
        level={3}
      >
        Finding details
        {#snippet actions()}
          <span class="text-meta text-text-muted tabular-nums">
            {results.items.length.toLocaleString()} of {finding.count.toLocaleString()}
          </span>
        {/snippet}
      </SectionHeading>
      <ul
        aria-labelledby={`${id}-heading`}
        class="divide-y divide-border-subtle"
      >
        {#each results.items as item (item.position)}
          {const itemUrl = $derived(
            origin && item.itemKey ? catalogHref(origin.connection.id, origin.library.id, item.itemKey) : undefined,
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
