<script lang="ts">
import { ApiRequestError, getErrorMessage } from "$/lib/api/client";
import {
  mappingSources as getMappingSources,
  mappingState as getMappingState,
  type MappingPage,
  type MappingSourceResponse as MappingSource,
  type MappingStateResponse as MappingState,
  queryMappings,
  type QueryMappingsParams,
} from "$/lib/api/generated/client";
import { latestRequest } from "$/lib/api/latest-request";
import { mappingFilters } from "$/lib/api/mappings";
import MappingNavigation from "$/routes/mappings/MappingNavigation.svelte";
import MappingRecord from "$/routes/mappings/MappingRecord.svelte";
import MappingSearch from "$/routes/mappings/MappingSearch.svelte";
import { goto } from "$app/navigation";
import { resolve } from "$app/paths";
import { page as routePage } from "$app/state";
import { ArrowRight, Waypoints } from "@lucide/svelte";
import {
  Button,
  EmptyState,
  LoadingState,
  NoResults,
  Notice,
  PageFrame,
  Pagination,
  UnavailableState,
} from "@trakkin/svelte";
import { onDestroy, onMount } from "svelte";

const pageLimit = 50;
let mappingState = $state<MappingState>();
let mappingSources = $state<MappingSource[]>([]);
let loading = $state(true);
let errorMessage = $state("");
const filters = $derived(mappingFilters(routePage.url.searchParams));
let pages = $state<MappingPage[]>([]);
let pageIndex = $state(0);
let queryLoading = $state(false);
let queryError = $state("");
const filtered = $derived(Object.values(filters).some(Boolean));
const stateRequest = latestRequest();
const pageRequest = latestRequest();
const lifecycle = new AbortController();
const currentPage = $derived(pages[pageIndex]);
const query = $derived({ ...filters, limit: pageLimit });

onMount(() => {
  void loadState();
});
onDestroy(() => lifecycle.abort());

$effect(() => {
  const fingerprint = mappingState?.fingerprint;
  const params = query;
  pages = [];
  pageIndex = 0;
  queryError = "";
  if (!fingerprint) {
    pageRequest.cancel();
    queryLoading = false;
    return;
  }
  void loadPage({ ...params, expectedFingerprint: fingerprint });
});

async function loadState(): Promise<void> {
  const signal = stateRequest.start(lifecycle.signal);
  loading = true;
  errorMessage = "";
  try {
    const [next, sources] = await Promise.all([getMappingState({ signal }), getMappingSources({ signal })]);
    if (signal.aborted) return;
    mappingState = next;
    mappingSources = sources.sources;
  } catch (error) {
    if (!signal.aborted) errorMessage = message(error);
  } finally {
    if (!signal.aborted) loading = false;
  }
}

async function loadPage(params: QueryMappingsParams): Promise<void> {
  const signal = pageRequest.start(lifecycle.signal);
  queryLoading = true;
  queryError = "";
  try {
    const page = await queryMappings(params, { signal });
    if (signal.aborted) return;
    if (params.cursor) {
      pages = [...pages, page];
      pageIndex += 1;
    } else {
      pages = [page];
    }
  } catch (error) {
    if (!signal.aborted) handleQueryError(error);
  } finally {
    if (!signal.aborted) queryLoading = false;
  }
}

async function nextPage(): Promise<void> {
  const page = currentPage;
  if (!page?.nextCursor || queryLoading) return;
  if (pages[pageIndex + 1]) {
    pageIndex += 1;
    return;
  }
  await loadPage({ ...query, expectedFingerprint: page.fingerprint, cursor: page.nextCursor });
}

function handleQueryError(error: unknown): void {
  if (error instanceof ApiRequestError && error.code === "mappings_changed") {
    void loadState();
  } else {
    queryError = message(error);
  }
}

function message(error: unknown): string {
  return getErrorMessage(error, "Mappings are unavailable");
}
</script>

<PageFrame
  title="Mappings"
  refresh={{ label: "Refresh mappings", busy: loading, onclick: loadState }}
>
  <MappingNavigation />
  {#if errorMessage && mappingState}<Notice banner>{errorMessage}</Notice>{/if}
  {#if loading && !mappingState}
    <LoadingState label="Loading mappings&hellip;" />
  {:else if !mappingState}
    <UnavailableState
      title="Mappings unavailable"
      message={errorMessage}
      retry={loadState}
    />
  {:else}
    <MappingSearch
      sources={mappingSources}
      {filters}
    />
    {#if queryError && currentPage?.items.length}<Notice banner>{queryError}</Notice>{/if}
    {#if queryLoading && !currentPage}
      <LoadingState label="Loading mappings&hellip;" />
    {:else if queryError && !currentPage?.items.length}
      <UnavailableState
        title="Mappings unavailable"
        message={queryError}
        retry={loadState}
      />
    {:else if !currentPage?.items.length && filtered}
      <NoResults
        fill
        title="No mappings found"
        onclear={() => void goto(resolve("/mappings"))}
      />
    {:else if !currentPage?.items.length}
      <EmptyState
        fill
        role="status"
        icon={Waypoints}
        title="No mappings found"
        description="Import mappings from a Git repository."
      >
        {#snippet actions()}
          <Button
            size="sm"
            href={resolve("/mappings/sources")}>Add mapping source<ArrowRight size={14} /></Button
          >
        {/snippet}
      </EmptyState>
    {:else}
      <div class="min-h-0 flex-1 overflow-y-auto">
        <div
          aria-hidden="true"
          class="page-gutter sticky top-0 z-1 hidden border-b border-border-subtle bg-surface-raised py-2 text-meta font-medium text-text-muted sm:block"
        >
          <div class="mapping-claim-grid">
            <span class="pl-5">Mapping</span>
            <span class="hidden xl:block">Source</span>
          </div>
        </div>
        <ul
          aria-label="Mapping claims"
          class="divide-y divide-border-subtle"
        >
          {#each currentPage.items as claim (claim.claimId)}
            <MappingRecord
              {claim}
              sources={mappingSources}
            />
          {/each}
        </ul>
      </div>
    {/if}
    <footer
      class="page-gutter flex shrink-0 flex-wrap items-center justify-between gap-x-4 gap-y-1 border-t border-border-subtle py-2 text-meta text-text-muted"
    >
      <dl
        aria-label="Mapping records"
        class="flex items-baseline gap-1.5 whitespace-nowrap"
      >
        <dt class="order-2">{mappingState.records === "1" ? "record" : "records"}</dt>
        <dd class="tabular-nums text-text-secondary">{BigInt(mappingState.records).toLocaleString()}</dd>
      </dl>
      <Pagination
        label="Mapping pagination"
        class="ml-auto"
        {pageIndex}
        loading={queryLoading}
        hasNext={!!currentPage?.nextCursor}
        onprevious={() => pageIndex--}
        onnext={nextPage}
      />
    </footer>
  {/if}
</PageFrame>
