<script lang="ts">
import { goto } from "$app/navigation";
import { resolve } from "$app/paths";
import { page as routePage } from "$app/state";
import ArrowRight from "@lucide/svelte/icons/arrow-right";
import Plus from "@lucide/svelte/icons/plus";
import Waypoints from "@lucide/svelte/icons/waypoints";
import type { MappingDraft } from "@trakkin/mapping-editor";
import {
  AlertDialog,
  Button,
  DetailNavigation,
  EmptyState,
  LoadingState,
  NoResults,
  Notice,
  PageFrame,
  Pagination,
  UnavailableState,
} from "@trakkin/svelte";
import { onDestroy, onMount, tick, untrack } from "svelte";
import { ApiRequestError, getErrorMessage } from "#/lib/api/client.ts";
import {
  decideMapping,
  deleteMapping,
  mappingSources as getMappingSources,
  mappingState as getMappingState,
  type MappingPage,
  type MappingResult,
  type MappingSourceResponse as MappingSource,
  type MappingStateResponse as MappingState,
  queryMappings,
  type QueryMappingsParams,
  revertMapping,
  saveMapping,
} from "#/lib/api/generated/client.ts";
import { latestRequest } from "#/lib/api/latest-request.ts";
import { mappingDraft, mappingDraftFrom } from "#/lib/api/mappings.ts";
import MappingEditor from "#/lib/components/mappings/MappingEditor.svelte";
import { mappingHref } from "#/lib/presentation/links.ts";
import {
  closeMappingEditor,
  mappingEditorQuery,
  openMappingEditor,
  type MappingEditorQuery,
} from "#/lib/state/mapping-editor.ts";
import { currentUser } from "#/lib/state/session.ts";
import { mappingFilters } from "#/routes/mappings/filters.ts";
import MappingInspector from "#/routes/mappings/MappingInspector.svelte";
import MappingNavigation from "#/routes/mappings/MappingNavigation.svelte";
import MappingRow from "#/routes/mappings/MappingRow.svelte";
import MappingSearch from "#/routes/mappings/MappingSearch.svelte";

const pageLimit = 50;
let mappingState = $state<MappingState>();
let mappingSources = $state<MappingSource[]>([]);
let loading = $state(true);
let error = $state("");
const filters = $derived(mappingFilters(routePage.url.searchParams));
let pages = $state<MappingPage[]>([]);
let pageIndex = $state(0);
let selected = $state.raw<MappingResult>();
let list = $state<HTMLElement>();
let viewport = $state<HTMLDivElement>();
let queryLoading = $state(false);
let queryError = $state("");
let busy = $state(false);
let editorOpen = $state(false);
let editing = $state<MappingResult>();
let editorDraft = $state<MappingDraft>();
let editorUnavailable = $state("");
let editorFingerprint = "";
const editorQuery = $derived(mappingEditorQuery());
const editorKey = $derived(JSON.stringify(editorQuery));
const editorReady = $derived(!!$currentUser?.admin && !!mappingState);
let removeOpen = $state(false);
let removeError = $state("");
let removeTarget = $state<MappingResult>();
let removeFingerprint = $state("");
let removeAction = $state<"delete" | "revert">("delete");
let returnFocus: HTMLElement | undefined;
const stateRequest = latestRequest();
const pageRequest = latestRequest();
const lifecycle = new AbortController();
const currentPage = $derived(pages[pageIndex]);
const query = $derived({ ...filters, limit: pageLimit });
const selectedIndex = $derived(currentPage?.items.findIndex(({ claimId }) => claimId === selected?.claimId) ?? -1);

onMount(() => {
  void loadState();
});
onDestroy(() => lifecycle.abort());

$effect(() => {
  void editorKey;
  editorOpen = false;
  editorUnavailable = "";
  if (!editorReady) return;
  const query = untrack(() => editorQuery);
  if (!query) return;
  const controller = new AbortController();
  untrack(() => void prepareEditor(query, controller.signal));
  return () => controller.abort();
});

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

async function loadState() {
  const signal = stateRequest.start(lifecycle.signal);
  loading = true;
  error = "";
  try {
    const [next, sources] = await Promise.all([getMappingState({ signal }), getMappingSources({ signal })]);
    if (signal.aborted) return;
    mappingState = next;
    mappingSources = sources.sources;
  } catch (cause) {
    if (!signal.aborted) error = message(cause);
  } finally {
    if (!signal.aborted) loading = false;
  }
}

async function loadPage(params: QueryMappingsParams) {
  const signal = pageRequest.start(lifecycle.signal);
  queryLoading = true;
  queryError = "";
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
    handleQueryError(cause);
  } finally {
    if (!signal.aborted) queryLoading = false;
  }
}

function showPage(index: number) {
  pageIndex = index;
  if (viewport) viewport.scrollTop = 0;
  selected = undefined;
}

async function nextPage() {
  const page = currentPage;
  if (!page?.nextCursor || queryLoading) return;
  if (pages[pageIndex + 1]) {
    showPage(pageIndex + 1);
    return;
  }
  await loadPage({ ...query, expectedFingerprint: page.fingerprint, cursor: page.nextCursor });
}

function handleQueryError(cause: unknown) {
  if (cause instanceof ApiRequestError && cause.code === "mappings_changed") {
    void loadState();
  } else {
    queryError = message(cause);
  }
}

function sourceName(id: string) {
  if (id === "local") return "Local changes";
  return mappingSources.find((source) => source.id === id)?.displayName ?? id;
}

async function selectMapping(index: number) {
  selected = currentPage?.items[index];
  await tick();
  list?.querySelector<HTMLElement>("[aria-pressed=true]")?.scrollIntoView({ block: "nearest" });
}

async function closeDetails() {
  const trigger = list?.querySelector<HTMLElement>("[aria-pressed=true]");
  selected = undefined;
  await tick();
  trigger?.focus();
}

function message(cause: unknown) {
  return getErrorMessage(cause, "Couldn't load mappings.");
}

function rememberFocus() {
  returnFocus = document.activeElement instanceof HTMLElement ? document.activeElement : undefined;
}

function restoreFocus(event: Event) {
  event.preventDefault();
  (returnFocus?.isConnected && returnFocus !== document.body
    ? returnFocus
    : document.getElementById("new-mapping")
  )?.focus();
}

async function prepareEditor(query: MappingEditorQuery, signal: AbortSignal) {
  editorFingerprint = mappingState?.fingerprint ?? "";
  try {
    const claim = query.edit ? await findClaim(query.edit, signal) : undefined;
    const draft = await openingDraft(claim, signal);
    if (signal.aborted) return;
    editing = claim;
    editorDraft = draft;
    editorOpen = true;
  } catch (cause) {
    if (!signal.aborted) editorUnavailable = getErrorMessage(cause, "Couldn't load this mapping.");
  }
}

async function openingDraft(claim: MappingResult | undefined, signal: AbortSignal) {
  if (claim) return mappingDraft(claim.canonicalRecord, signal);
  if (filters.endpoint) return mappingDraftFrom(filters.endpoint, signal);
  return { text: "", form: null, entries: {} };
}

async function findClaim(claimId: string, signal: AbortSignal) {
  const claim =
    currentPage?.items.find((item) => item.claimId === claimId) ??
    (await queryMappings({ claimId, limit: 1 }, { signal })).items[0];
  if (!claim) throw new Error("This mapping no longer exists.");
  return claim;
}

async function submitEditor(record: string) {
  busy = true;
  stateRequest.cancel();
  loading = false;
  try {
    mappingState = await saveMapping(
      {
        expectedFingerprint: editorFingerprint,
        record,
        replaces: editing?.claimId,
      },
      { signal: lifecycle.signal },
    );
  } catch (cause) {
    if (cause instanceof ApiRequestError && cause.code === "mappings_changed") {
      await loadState();
      editorFingerprint = mappingState?.fingerprint ?? editorFingerprint;
    }
    throw cause;
  } finally {
    busy = false;
  }
}

async function changeDecision(claim: MappingResult) {
  if (!mappingState || busy) return;
  busy = true;
  queryError = "";
  try {
    mappingState = await decideMapping(
      claim.claimId,
      { expectedFingerprint: mappingState.fingerprint, rejected: !claim.rejected },
      { signal: lifecycle.signal },
    );
  } catch (cause) {
    handleQueryError(cause);
  } finally {
    busy = false;
  }
}

function confirmRemove(claim: MappingResult, action: "delete" | "revert" = "delete") {
  if (!mappingState || busy) return;
  rememberFocus();
  removeTarget = claim;
  removeFingerprint = mappingState.fingerprint;
  removeAction = action;
  removeError = "";
  removeOpen = true;
}

async function removeMapping() {
  if (!removeFingerprint || !removeTarget || busy) return;
  busy = true;
  removeError = "";
  try {
    mappingState = await (removeAction === "revert" ? revertMapping : deleteMapping)(
      removeTarget.claimId,
      { expectedFingerprint: removeFingerprint },
      { signal: lifecycle.signal },
    );
    removeOpen = false;
  } catch (cause) {
    removeError = message(cause);
    if (cause instanceof ApiRequestError && cause.code === "mappings_changed") void loadState();
  } finally {
    busy = false;
  }
}
</script>

<PageFrame
  title="Mappings"
  refresh={{ label: "Refresh mappings", loading, disabled: busy, onclick: loadState }}
>
  {#if $currentUser?.admin}<MappingNavigation />{/if}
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
      sources={mappingSources}
      {filters}
    >
      {#if $currentUser?.admin}
        <Button
          id="new-mapping"
          disabled={busy}
          onclick={() => openMappingEditor({ edit: null })}
          icon={Plus}
        >
          New mapping
        </Button>
      {/if}
    </MappingSearch>
    {#if queryError && currentPage?.items.length}<Notice banner>{queryError}</Notice>{/if}
    {#if queryLoading && !currentPage}
      <LoadingState label="Loading mappings&hellip;" />
    {:else if queryError && !currentPage?.items.length}
      <UnavailableState
        title="Mappings unavailable"
        description={queryError}
        onretry={loadState}
      />
    {:else if !currentPage?.items.length && mappingState.records !== "0"}
      <NoResults
        fill
        title={filters.catalogOnly ? "No mappings in your catalog" : "No mappings found"}
        clearLabel={filters.catalogOnly ? "Show all mappings" : undefined}
        onclear={() =>
          void goto(mappingHref(filters.catalogOnly ? Object.fromEntries(routePage.url.searchParams) : {}))}
      />
    {:else if !currentPage?.items.length}
      <EmptyState
        fill
        role="status"
        icon={Waypoints}
        title="No mappings found"
        description={$currentUser?.admin
          ? "Link two titles yourself or import mappings from a Git repository."
          : "An administrator can add shared mappings."}
      >
        {#snippet actions()}
          {#if $currentUser?.admin}
            <Button
              size="sm"
              href={resolve("mappings/sources?create=1")}
            >
              Add mapping source<ArrowRight size={14} />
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
          {#each currentPage.items as claim (claim.claimId)}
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
        aria-busy={queryLoading}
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
        loading={queryLoading}
        hasNext={!!currentPage?.nextCursor}
        onprevious={() => showPage(pageIndex - 1)}
        onnext={nextPage}
      />
    </footer>
  {/if}
</PageFrame>

{#if selected}
  {const claim = $derived(selected)}
  <MappingInspector
    {claim}
    {sourceName}
    {busy}
    onclose={closeDetails}
    onedit={() => openMappingEditor({ edit: claim.claimId })}
    ondecision={() => changeDecision(claim)}
    onremove={(action) => confirmRemove(claim, action)}
  >
    {#snippet navigation()}
      <DetailNavigation
        label="mapping"
        position={selectedIndex}
        total={currentPage?.items.length ?? 0}
        disabled={busy || queryLoading || removeOpen || editorOpen}
        onprevious={selectedIndex > 0 ? () => selectMapping(selectedIndex - 1) : undefined}
        onnext={selectedIndex + 1 < (currentPage?.items.length ?? 0)
          ? () => selectMapping(selectedIndex + 1)
          : undefined}
      />
    {/snippet}
  </MappingInspector>
{/if}

{#if editorDraft}
  <MappingEditor
    bind:open={
      () => editorOpen,
      (next) => {
        if (next) return;
        editorOpen = false;
        closeMappingEditor();
      }
    }
    draft={editorDraft}
    editing={!!editing}
    onsave={submitEditor}
  />
{/if}

<AlertDialog.Root
  bind:open={
    () => !!editorUnavailable,
    (next) => {
      if (!next) closeMappingEditor();
    }
  }
>
  <AlertDialog.Message title="Mapping unavailable">{editorUnavailable}</AlertDialog.Message>
</AlertDialog.Root>

<AlertDialog.Root bind:open={removeOpen}>
  <AlertDialog.Confirm
    onCloseAutoFocus={restoreFocus}
    title={removeAction === "revert" ? "Revert local decision?" : "Delete mapping?"}
    variant={removeAction === "revert" ? "primary" : "danger"}
    confirmLabel={removeAction === "revert" ? "Revert" : "Delete"}
    {busy}
    error={removeError}
    onconfirm={removeMapping}
  >
    {#if removeAction === "revert"}
      <span class="block">Undo your local change to this mapping.</span>
    {/if}
    <span class="block wrap-anywhere border-l-2 border-border-strong pl-3 font-mono text-text-secondary">
      {removeTarget?.canonicalStatement}
    </span>
  </AlertDialog.Confirm>
</AlertDialog.Root>
