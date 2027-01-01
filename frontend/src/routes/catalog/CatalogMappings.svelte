<script lang="ts">
import { resolve } from "$app/paths";
import ArrowUpRight from "@lucide/svelte/icons/arrow-up-right";
import Link2 from "@lucide/svelte/icons/link-2";
import ListOrdered from "@lucide/svelte/icons/list-ordered";
import Plus from "@lucide/svelte/icons/plus";
import Waypoints from "@lucide/svelte/icons/waypoints";
import { MappingOperator, relationLabel } from "@trakkin/mapping-editor";
import { Button, LoadingState, Notice, SectionHeading } from "@trakkin/svelte";
import { getAbortSignal } from "svelte";
import { getCatalogIdentifiers } from "#/lib/api/catalog.ts";
import { getErrorMessage } from "#/lib/api/client.ts";
import { listMappings, type Item, type ItemIdentifiers, type MappingResult } from "#/lib/api/generated/client.ts";
import IdentifierPrecedence from "#/lib/components/catalog/IdentifierPrecedence.svelte";
import CatalogMatches from "#/lib/components/mappings/CatalogMatches.svelte";
import MappingReferences from "#/lib/components/mappings/MappingReferences.svelte";
import MappingStatus from "#/lib/components/mappings/MappingStatus.svelte";
import ResultsFooter from "#/lib/components/ResultsFooter.svelte";
import { mappingHref } from "#/lib/presentation/links.ts";
import { PagedResults } from "#/lib/state/paged-results.svelte.ts";
import { currentUser } from "#/lib/state/session.ts";

type Props = { item: Item; libraryId: string; libraryName: string };

type Request = { endpoint: string; cursor?: string };

type Cursor = { fingerprint: string; pending: Request[] };

let { item, libraryId, libraryName }: Props = $props();

const batchSize = 10;
const results = new PagedResults<MappingResult, Cursor>("Couldn't load mappings.");
let identifiers = $state<ItemIdentifiers>();
let error = $state("");
let revision = $state(0);
let ordering = $state(false);
const endpoints = $derived([
  ...new Set([...(identifiers?.own ?? []), ...(identifiers?.alternates ?? [])].map(({ root }) => root)),
]);
const mappings = $derived([...new Map(results.items.map((mapping) => [mapping.mappingId, mapping])).values()]);

$effect(() => {
  void revision;
  void loadIdentifiers(getAbortSignal());
});

$effect(() => {
  if (!identifiers) return;
  const initial = endpoints.map((endpoint) => ({ endpoint }));
  results.start((cursor, signal) => fetchBatch(cursor?.pending ?? initial, cursor?.fingerprint, signal));
});

async function loadIdentifiers(signal: AbortSignal) {
  identifiers = undefined;
  error = "";
  try {
    const result = await getCatalogIdentifiers(libraryId, item.key, signal);
    if (!signal.aborted) identifiers = result;
  } catch (cause) {
    if (!signal.aborted) error = getErrorMessage(cause, "Couldn't load identifiers.");
  }
}

async function fetchBatch(pending: Request[], expectedFingerprint: string | undefined, signal: AbortSignal) {
  const batch = pending.slice(0, batchSize);
  const pages = await Promise.all(
    batch.map((request) => listMappings({ ...request, expectedFingerprint, limit: 30 }, { signal })),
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
</script>

<section
  aria-label="Mapping identifiers"
  class="space-y-2"
>
  <SectionHeading
    icon={Link2}
    level={3}
  >
    Identifiers
    {#snippet actions()}
      <Button
        size="xs"
        variant="ghost"
        icon={ListOrdered}
        onclick={() => (ordering = true)}
      >
        Match order
      </Button>
    {/snippet}
  </SectionHeading>
  {#if error}
    <Notice>
      {error}
      {#snippet actions()}
        <Button
          size="sm"
          onclick={() => revision++}
        >
          Retry
        </Button>
      {/snippet}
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
      <p class="text-label leading-5 text-text-muted">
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
    {libraryId}
    {libraryName}
    onsaved={() => revision++}
    onclose={() => (ordering = false)}
  />
{/if}
<section
  aria-label="Mapping rules"
  class="space-y-2"
>
  <SectionHeading
    icon={Waypoints}
    level={3}
  >
    Mapping rules
    {#snippet actions()}
      {#if $currentUser?.admin && endpoints.length}
        <Button
          size="xs"
          variant="ghost"
          icon={Plus}
          href={mappingHref({ endpoint: endpoints[0] }, true)}
        >
          New mapping
        </Button>
      {/if}
      <a
        href={endpoints.length ? mappingHref({ endpoint: endpoints[0] }) : resolve("mappings")}
        class="inline-flex items-center gap-1 text-meta text-text-muted hover:text-text-primary"
      >
        Manage<ArrowUpRight
          size={12}
          aria-hidden="true"
        />
      </a>
    {/snippet}
  </SectionHeading>
  {#if mappings.length}
    <ul class="divide-y divide-border-subtle">
      {#each mappings as mapping (mapping.mappingId)}
        <li class="py-3.5">
          <div class="flex items-center justify-between gap-2">
            <span class="inline-flex items-center gap-1.5 text-meta text-text-muted">
              <MappingOperator
                value={mapping.form.operator}
                inline
              />{relationLabel(mapping.form.operator)}
            </span>
            <MappingStatus rejected={mapping.rejected} />
          </div>
          <p class="mt-2 whitespace-pre-wrap break-all font-mono text-meta leading-5 text-text-secondary">
            {mapping.canonicalStatement}
          </p>
          {#if mapping.catalogItems.length}
            <div class="mt-2 empty:hidden">
              <CatalogMatches
                items={mapping.catalogItems.filter(
                  (match) => match.libraryId !== libraryId || match.itemKey !== item.key,
                )}
              />
            </div>
          {/if}
        </li>
      {/each}
    </ul>
  {:else if identifiers && !results.loading && !results.error && !results.cursor}
    <p class="text-label text-text-muted">No mapping rules match this item.</p>
  {/if}
  <ResultsFooter
    {results}
    loadingLabel="Loading mappings&hellip;"
    moreLabel="Load more mappings"
    onretry={() => revision++}
  />
</section>
