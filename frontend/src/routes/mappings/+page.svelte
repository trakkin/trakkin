<script lang="ts">
import { goto } from "$app/navigation";
import { resolve } from "$app/paths";
import { page as routePage } from "$app/state";
import Plus from "@lucide/svelte/icons/plus";
import Waypoints from "@lucide/svelte/icons/waypoints";
import {
  Button,
  DetailNavigation,
  EmptyState,
  LoadingState,
  NoResults,
  Notice,
  Pagination,
  UnavailableState,
} from "@trakkin/svelte";
import { onDestroy, onMount, tick } from "svelte";
import { ApiRequestError, getErrorMessage } from "#/lib/api/client.ts";
import {
  decideMapping,
  mappingSources as getMappingSources,
  mappingState as getMappingState,
  type MappingPage,
  type MappingResult,
  type MappingSourceResponse as MappingSource,
  type MappingStateResponse as MappingState,
  queryMappings,
  type QueryMappingsParams,
} from "#/lib/api/generated/client.ts";
import { latestRequest } from "#/lib/api/latest-request.ts";
import { mappings } from "#/lib/components/layout/navigation.ts";
import SectionFrame from "#/lib/components/layout/SectionFrame.svelte";
import { mappingHref } from "#/lib/presentation/links.ts";
import { focusReturn } from "#/lib/state/focus.ts";
import { openMappingEditor } from "#/lib/state/mapping-editor.ts";
import { currentUser } from "#/lib/state/session.ts";
import { mappingFilters } from "#/routes/mappings/filters.ts";
import MappingEditorLoader from "#/routes/mappings/MappingEditorLoader.svelte";
import MappingInspector from "#/routes/mappings/MappingInspector.svelte";
import MappingRemoval from "#/routes/mappings/MappingRemoval.svelte";
import MappingRow from "#/routes/mappings/MappingRow.svelte";
import MappingSearch from "#/routes/mappings/MappingSearch.svelte";

const pageLimit = 50;
const lifetime = new AbortController();
const stateRequest = latestRequest();
const pageRequest = latestRequest();
const focus = focusReturn("new-mapping");
let list = $state<HTMLElement>();
let viewport = $state<HTMLDivElement>();
let mappingState = $state.raw<MappingState>();
let sources = $state.raw<MappingSource[]>([]);
let loading = $state(true);
let error = $state("");
let pages = $state.raw<MappingPage[]>([]);
let pageIndex = $state(0);
let paging = $state(false);
let pageError = $state("");
let selected = $state.raw<MappingResult>();
let busy = $state(false);
let removal = $state.raw<{ claim: MappingResult; revert: boolean; fingerprint: string }>();
let removeOpen = $state(false);
const filters = $derived(mappingFilters(routePage.url.searchParams));
const query = $derived({ ...filters, limit: pageLimit });
const currentPage = $derived(pages[pageIndex]);
const claims = $derived(currentPage?.items ?? []);
const selectedIndex = $derived(claims.findIndex(({ claimId }) => claimId === selected?.claimId));

$effect(() => {
  const fingerprint = mappingState?.fingerprint;
  const params = query;
  pages = [];
  pageIndex = 0;
  pageError = "";
  if (!fingerprint) {
    pageRequest.cancel();
    paging = false;
    return;
  }
  void loadPage({ ...params, expectedFingerprint: fingerprint });
});

onMount(() => void loadState());

onDestroy(() => lifetime.abort());

async function loadState() {
  const signal = stateRequest.start(lifetime.signal);
  loading = true;
  error = "";
  try {
    const [next, directory] = await Promise.all([getMappingState({ signal }), getMappingSources({ signal })]);
    if (signal.aborted) return;
    mappingState = next;
    sources = directory.sources;
    return next.fingerprint;
  } catch (cause) {
    if (!signal.aborted) error = getErrorMessage(cause, "Couldn't load mappings.");
  } finally {
    if (!signal.aborted) loading = false;
  }
}

function changed(next: MappingState) {
  stateRequest.cancel();
  loading = false;
  mappingState = next;
}

async function loadPage(params: QueryMappingsParams) {
  const signal = pageRequest.start(lifetime.signal);
  paging = true;
  pageError = "";
  try {
    const page = await queryMappings(params, { signal });
    if (signal.aborted) return;
    if (params.cursor) {
      pages = [...pages, page];
      showPage(pageIndex + 1);
    } else {
      pages = [page];
      selected = page.items.find(({ claimId }) => claimId === selected?.claimId);
    }
  } catch (cause) {
    if (signal.aborted) return;
    if (!params.cursor) selected = undefined;
    reportPage(cause);
  } finally {
    if (!signal.aborted) paging = false;
  }
}

function reportPage(cause: unknown) {
  if (cause instanceof ApiRequestError && cause.code === "mappings_changed") void loadState();
  else pageError = getErrorMessage(cause, "Couldn't load mappings.");
}

function showPage(index: number) {
  pageIndex = index;
  if (viewport) viewport.scrollTop = 0;
  selected = undefined;
}

async function nextPage() {
  if (!currentPage?.nextCursor || paging) return;
  if (pages[pageIndex + 1]) return showPage(pageIndex + 1);
  await loadPage({ ...query, expectedFingerprint: currentPage.fingerprint, cursor: currentPage.nextCursor });
}

function sourceName(id: string) {
  if (id === "local") return "Local changes";
  return sources.find((source) => source.id === id)?.displayName ?? id;
}

async function select(index: number) {
  selected = claims[index];
  await tick();
  list?.querySelector<HTMLElement>("[aria-pressed=true]")?.scrollIntoView({ block: "nearest" });
}

async function closeDetails() {
  const trigger = list?.querySelector<HTMLElement>("[aria-pressed=true]");
  selected = undefined;
  await tick();
  trigger?.focus();
}

async function changeDecision(claim: MappingResult) {
  if (!mappingState || busy) return;
  busy = true;
  pageError = "";
  try {
    mappingState = await decideMapping(
      claim.claimId,
      { expectedFingerprint: mappingState.fingerprint, rejected: !claim.rejected },
      { signal: lifetime.signal },
    );
  } catch (cause) {
    reportPage(cause);
  } finally {
    busy = false;
  }
}

function confirmRemoval(claim: MappingResult, revert: boolean) {
  if (!mappingState || busy) return;
  focus.remember();
  removal = { claim, revert, fingerprint: mappingState.fingerprint };
  removeOpen = true;
}
</script>

<SectionFrame
  section={mappings}
  refresh={{ label: "Refresh mappings", loading, disabled: busy, onclick: loadState }}
>
  {#if error && mappingState}<Notice banner>{error}</Notice>{/if}
  {#if loading && !mappingState}
    <LoadingState label="Loading mappings&hellip;" />
  {:else if !mappingState}
    <UnavailableState
      title="Mappings unavailable"
      description={error}
      onretry={loadState}
    />
  {:else}
    <MappingSearch
      {sources}
      {filters}
    >
      {#if $currentUser?.admin}
        <Button
          id="new-mapping"
          variant="primary"
          disabled={busy}
          onclick={() => openMappingEditor({ edit: null })}
          icon={Plus}
        >
          New mapping
        </Button>
      {/if}
    </MappingSearch>
    {#if pageError && claims.length}<Notice banner>{pageError}</Notice>{/if}
    {#if paging && !currentPage}
      <LoadingState label="Loading mappings&hellip;" />
    {:else if pageError && !claims.length}
      <UnavailableState
        title="Mappings unavailable"
        description={pageError}
        onretry={loadState}
      />
    {:else if !claims.length && mappingState.records !== "0"}
      <NoResults
        fill
        title={filters.catalogOnly ? "No mappings in your catalog" : "No matching mappings"}
        clearLabel={filters.catalogOnly ? "Show all mappings" : undefined}
        onclear={() =>
          void goto(mappingHref(filters.catalogOnly ? Object.fromEntries(routePage.url.searchParams) : {}))}
      />
    {:else if !claims.length}
      <EmptyState
        fill
        icon={Waypoints}
        title="No mappings"
        description={$currentUser?.admin
          ? "Link two titles yourself or import mappings from a Git repository."
          : "An administrator can add shared mappings."}
      >
        {#snippet actions()}
          {#if $currentUser?.admin}
            <Button
              size="sm"
              icon={Plus}
              href={resolve("mappings/sources?create=1")}
            >
              Add mapping source
            </Button>
          {/if}
        {/snippet}
      </EmptyState>
    {:else}
      <div
        bind:this={viewport}
        class="@container min-h-0 flex-1 overflow-y-auto"
      >
        <div
          aria-hidden="true"
          class="page-gutter mapping-row sticky top-0 z-1 border-b border-border-subtle bg-surface-raised py-2 text-meta font-medium text-text-muted"
        >
          <span>Mapping</span>
          <span class="@max-4xl:hidden">Source</span>
          <span>Status</span>
        </div>
        <ul
          bind:this={list}
          aria-label="Mapping claims"
          class="divide-y divide-border-subtle"
        >
          {#each claims as claim (claim.claimId)}
            <MappingRow
              {claim}
              source={sourceName(claim.selectedSource)}
              selected={claim.claimId === selected?.claimId}
              onselect={() => (selected = claim)}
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
        aria-live="polite"
        aria-busy={paging}
        class="flex min-w-0 flex-wrap items-center gap-x-3 gap-y-1"
      >
        {#if currentPage}
          <div class="flex items-baseline gap-1.5 whitespace-nowrap">
            <dt class="order-2">{currentPage.records === "1" ? "record" : "records"}</dt>
            <dd class="tabular-nums text-text-secondary">{BigInt(currentPage.records).toLocaleString()}</dd>
          </div>
          <div class="flex items-baseline gap-1.5 whitespace-nowrap">
            <dt class="order-2">included</dt>
            <dd class="tabular-nums text-text-secondary">{BigInt(currentPage.active).toLocaleString()}</dd>
          </div>
          <div class="flex items-baseline gap-1.5 whitespace-nowrap">
            <dt class="order-2">excluded</dt>
            <dd class="tabular-nums text-text-secondary">{BigInt(currentPage.rejected).toLocaleString()}</dd>
          </div>
        {/if}
      </dl>
      <Pagination
        label="Mapping pagination"
        class="ml-auto"
        {pageIndex}
        loading={paging}
        hasNext={!!currentPage?.nextCursor}
        onprevious={() => showPage(pageIndex - 1)}
        onnext={nextPage}
      />
    </footer>
  {/if}
</SectionFrame>

{#if selected}
  {const claim = $derived(selected)}
  <MappingInspector
    {claim}
    {sourceName}
    {busy}
    onclose={closeDetails}
    onedit={() => openMappingEditor({ edit: claim.claimId })}
    ondecision={() => changeDecision(claim)}
    onremove={(revert) => confirmRemoval(claim, revert)}
  >
    {#snippet navigation()}
      <DetailNavigation
        label="mapping"
        position={selectedIndex}
        total={claims.length}
        disabled={busy || paging}
        onprevious={selectedIndex > 0 ? () => select(selectedIndex - 1) : undefined}
        onnext={selectedIndex + 1 < claims.length ? () => select(selectedIndex + 1) : undefined}
      />
    {/snippet}
  </MappingInspector>
{/if}

{#if $currentUser?.admin && mappingState}
  <MappingEditorLoader
    fingerprint={mappingState.fingerprint}
    {claims}
    endpoint={filters.endpoint}
    onsaved={changed}
    onreload={loadState}
  />
{/if}

<MappingRemoval
  bind:open={removeOpen}
  claim={removal?.claim}
  revert={!!removal?.revert}
  fingerprint={removal?.fingerprint ?? ""}
  onremoved={changed}
  onreload={loadState}
  onrestorefocus={focus.restore}
/>
