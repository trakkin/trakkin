<script lang="ts">
import ArrowUpRight from "@lucide/svelte/icons/arrow-up-right";
import Check from "@lucide/svelte/icons/check";
import GitMerge from "@lucide/svelte/icons/git-merge";
import Link2 from "@lucide/svelte/icons/link-2";
import ListOrdered from "@lucide/svelte/icons/list-ordered";
import Plus from "@lucide/svelte/icons/plus";
import { MappingOperator } from "@trakkin/mapping-editor";
import { Button, LoadingState, Notice, SectionHeading } from "@trakkin/svelte";
import { getItemIdentifiers } from "#/lib/api/catalog.ts";
import { getErrorMessage } from "#/lib/api/client.ts";
import { queryMappings, type Item, type ItemIdentifiers, type MappingResult } from "#/lib/api/generated/client.ts";
import { mappingHref } from "#/lib/api/mappings.ts";
import { PagedResults } from "#/lib/api/paged-results.svelte.ts";
import IdentifierPrecedence from "#/lib/components/catalog/IdentifierPrecedence.svelte";
import CatalogMatches from "#/lib/components/mappings/CatalogMatches.svelte";
import MappingReferences from "#/lib/components/mappings/MappingReferences.svelte";
import { currentUser } from "#/lib/state/session.ts";

type Request = { endpoint: string; cursor?: string };
type Cursor = { fingerprint: string; pending: Request[] };
const batchSize = 10;

type Props = { item: Item; sourceId: string; sourceName: string };

let { item, sourceId, sourceName }: Props = $props();
let identifiers = $state<ItemIdentifiers>();
let failure = $state("");
let ordering = $state(false);
const endpoints = $derived([
  ...new Set([...(identifiers?.own ?? []), ...(identifiers?.alternates ?? [])].map(({ root }) => root)),
]);
const results = new PagedResults<MappingResult, Cursor>("Mappings could not be loaded.");
const mappings = $derived([...new Map(results.items.map((mapping) => [mapping.claimId, mapping])).values()]);
let revision = $state(0);

$effect(() => {
  void revision;
  const controller = new AbortController();
  identifiers = undefined;
  failure = "";
  getItemIdentifiers(sourceId, item.key, controller.signal).then(
    (value) => (identifiers = value),
    (cause) => {
      if (!controller.signal.aborted) failure = getErrorMessage(cause, "Identifiers could not be loaded.");
    },
  );
  return () => controller.abort();
});

$effect(() => {
  if (!identifiers) return;
  const initial = endpoints.map((endpoint) => ({ endpoint }));
  results.start((cursor, signal) => fetchBatch(cursor?.pending ?? initial, cursor?.fingerprint, signal));
});

async function fetchBatch(pending: Request[], expectedFingerprint: string | undefined, signal: AbortSignal) {
  const batch = pending.slice(0, batchSize);
  const pages = await Promise.all(
    batch.map((request) => queryMappings({ ...request, expectedFingerprint, limit: 30 }, { signal })),
  );
  const fingerprint = expectedFingerprint ?? pages[0]?.fingerprint;
  if (pages.some((page) => page.fingerprint !== fingerprint)) {
    throw new Error("Mappings changed while this page was loading. Retry to see the latest version.");
  }
  const remaining = pending.slice(batchSize);
  for (const [index, page] of pages.entries()) {
    if (page.nextCursor) remaining.push({ endpoint: batch[index].endpoint, cursor: page.nextCursor });
  }
  return {
    items: pages.flatMap((page) => page.items),
    nextCursor: remaining.length ? { fingerprint, pending: remaining } : undefined,
  };
}

function operatorLabel(operator: string) {
  if (operator === "<=>") return "Equivalent content";
  if (operator === "!<=>") return "Not equivalent";
  if (operator === "!=>") return "Does not imply";
  return "One-way implication";
}
</script>

<section aria-label="Mapping identifiers">
  <div class="mb-3 flex items-center gap-3">
    <SectionHeading
      icon={Link2}
      level={3}
      class="flex-1"
    >
      Identifiers
    </SectionHeading>
    <Button
      size="xs"
      variant="ghost"
      icon={ListOrdered}
      onclick={() => (ordering = true)}
    >
      Match order
    </Button>
  </div>
  {#if failure}
    <Notice tone="warning">
      {failure}
      {#snippet actions()}<Button
          size="sm"
          variant="ghost"
          onclick={() => revision++}
        >
          Retry identifiers
        </Button>{/snippet}
    </Notice>
  {:else if !identifiers}
    <LoadingState
      inline
      label="Loading identifiers&hellip;"
    />
  {:else}
    {#if identifiers.own.length}
      <MappingReferences references={identifiers.own} />
    {:else}
      <p class="text-label text-text-muted">No provider identifiers are available.</p>
    {/if}
    {#if identifiers.alternates.length}
      <p class="mt-3 text-label leading-5 text-text-muted">
        For each library its own identifiers don't reach, this item matches through the first of these that does.
      </p>
      <MappingReferences
        references={identifiers.alternates}
        ordered
      />
    {/if}
  {/if}
</section>
{#if ordering}
  <IdentifierPrecedence
    {sourceId}
    {sourceName}
    onclose={() => (ordering = false)}
    onsave={() => revision++}
  />
{/if}
<section
  aria-label="Mapping rules"
  class="mt-5"
>
  <div class="flex items-center gap-3">
    <SectionHeading
      icon={GitMerge}
      level={3}
      class="flex-1"
    >
      Mapping rules
    </SectionHeading>
    {#if $currentUser?.admin && endpoints.length}
      <Button
        size="xs"
        variant="ghost"
        icon={Plus}
        href={mappingHref(endpoints[0], true)}
      >
        New mapping
      </Button>
    {/if}
    <a
      href={mappingHref(endpoints[0])}
      class="inline-flex items-center gap-1 text-meta text-text-muted hover:text-text-primary"
    >
      Manage<ArrowUpRight size={12} />
    </a>
  </div>
  {#if results.error}
    <Notice
      tone="warning"
      class="mt-3"
    >
      {results.error}
      {#snippet actions()}<Button
          size="sm"
          variant="ghost"
          onclick={() => revision++}
        >
          Retry mappings
        </Button>{/snippet}
    </Notice>
  {/if}
  {#if mappings.length}
    <ul class="mt-2 divide-y divide-border-subtle">
      {#each mappings as mapping (mapping.claimId)}
        <li class="py-3.5">
          <div class="flex items-center justify-between gap-2">
            <span class="inline-flex items-center gap-1.5 text-meta text-text-muted">
              <MappingOperator
                value={mapping.operator}
                inline
              />{operatorLabel(mapping.operator)}
            </span>
            {#if mapping.rejected}
              <span class="text-meta text-warning">Excluded</span>
            {:else}
              <Check
                size={13}
                class="text-success"
                aria-label="Valid"
              />
            {/if}
          </div>
          <p class="mt-2 whitespace-pre-wrap break-all font-mono text-meta leading-5 text-text-secondary">
            {mapping.canonicalStatement}
          </p>
          {#if mapping.catalogItems?.length}
            <div class="mt-2 empty:hidden">
              <CatalogMatches
                items={mapping.catalogItems.filter(
                  (match) => match.sourceId !== sourceId || match.itemKey !== item.key,
                )}
              />
            </div>
          {/if}
        </li>
      {/each}
    </ul>
  {:else if results.loading || (!identifiers && !failure)}
    <LoadingState
      inline
      label="Loading mappings&hellip;"
    />
  {:else if identifiers && !results.error && !results.cursor}
    <p class="mt-3 text-label leading-5 text-text-muted">No mapping rules match this item.</p>
  {/if}
  {#if results.cursor && !results.error}
    <Button
      size="sm"
      variant="ghost"
      loading={results.loading}
      onclick={() => results.load()}
    >
      More mappings
    </Button>
  {/if}
</section>
