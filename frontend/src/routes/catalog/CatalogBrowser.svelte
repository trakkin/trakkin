<script lang="ts">
import { goto } from "$app/navigation";
import { resolve } from "$app/paths";
import { page } from "$app/state";
import ArrowRight from "@lucide/svelte/icons/arrow-right";
import Database from "@lucide/svelte/icons/database";
import Layers from "@lucide/svelte/icons/layers";
import LayoutGrid from "@lucide/svelte/icons/layout-grid";
import List from "@lucide/svelte/icons/list";
import ScanLine from "@lucide/svelte/icons/scan-line";
import {
  Button,
  Chip,
  EmptyState,
  FilterSwitch,
  LoadingState,
  NoResults,
  Notice,
  PageToolbar,
  Pagination,
  Tabs,
  UnavailableState,
} from "@trakkin/svelte";
import { onMount, untrack } from "svelte";
import type { CatalogEntry } from "#/lib/api/catalog.ts";
import { ApiRequestError, getErrorMessage } from "#/lib/api/client.ts";
import { getCatalog } from "#/lib/api/generated/client.ts";
import { latestRequest } from "#/lib/api/latest-request.ts";
import type { SourceDirectory } from "#/lib/api/source-directory.ts";
import { artworkImages } from "#/lib/presentation/artwork.ts";
import { CatalogPages, type CatalogWindow } from "#/routes/catalog/catalog-pages.ts";
import { catalogScan } from "#/routes/catalog/catalog-scan.svelte.ts";
import CatalogDetails from "#/routes/catalog/CatalogDetails.svelte";
import CatalogListing from "#/routes/catalog/CatalogListing.svelte";
import CatalogRecovery from "#/routes/catalog/CatalogRecovery.svelte";
import CatalogScanButton from "#/routes/catalog/CatalogScanButton.svelte";
import CatalogSearch from "#/routes/catalog/CatalogSearch.svelte";
import CatalogTrail from "#/routes/catalog/CatalogTrail.svelte";
import { connectionRows, entryName, entryRow, sourceRows, type CatalogRow } from "#/routes/catalog/listing.ts";
import { catalogUrl, readCatalogLocation, type CatalogLocation } from "#/routes/catalog/location.ts";
import { catalogLayout } from "#/routes/catalog/page-layout.ts";
import { type CatalogViewMode, catalogViewPreference, isCatalogViewMode } from "#/routes/catalog/preferences.ts";

type Props = { data: SourceDirectory; onreload: () => Promise<void> };

let { data, onreload }: Props = $props();
const location = $derived(readCatalogLocation(page.url));
const connectionId = $derived(location.connection);
const sourceId = $derived(location.source);
const parent = $derived(location.path.at(-1)?.key);
const descendants = $derived(location.descendants);
const appliedSearch = $derived(location.search);
const appliedFilter = $derived(location.filter);
const options = $derived({
  parent,
  search: appliedSearch.trim() || undefined,
  filter: appliedFilter || undefined,
  descendants: descendants || undefined,
});
const connections = $derived(connectionRows(data.sources));
const connection = $derived(connections.find((row) => row.id === connectionId));
const libraries = $derived(data.sources.filter((entry) => entry.connection.id === connectionId));
const sources = $derived(sourceRows(libraries));
const library = $derived(libraries.find((entry) => entry.source.id === sourceId));
const source = $derived(library?.source);
const crumbs = $derived([
  { label: "Connections", name: "Connections", select: showConnections },
  ...(connection ? [{ label: connection.name, name: `Sources in ${connection.label}`, select: showSources }] : []),
  ...(source
    ? [{ label: source.displayName, name: `Catalog for ${source.displayName}`, select: () => setDepth(0) }]
    : []),
  ...location.path.map(({ title }, index) => ({ label: title, name: title, select: () => setDepth(index + 1) })),
]);

let query = $state("");
let pendingSearch: string | undefined;
let currentPage = $state.raw<CatalogWindow>();
const browse = $derived({ library: source, filters: options, pages: new CatalogPages() });
let activeBrowse: typeof browse | undefined;
let anchor = 0;
let inspected = $state.raw<CatalogEntry>();
let space = $state.raw<DOMRectReadOnly>();
let results = $state<HTMLDivElement>();
let loading = $state(false);
let paging = $state(false);
let errorMessage = $state("");
let invalidSearch = $state(false);
let view = $state<CatalogViewMode>("grid");
let viewport = $state<HTMLElement>();
let toolbar = $state<HTMLDivElement>();
let inspector = $state<HTMLElement>();
let inspectionTrigger: HTMLButtonElement | undefined;
const pageRequest = latestRequest();
const layout = $derived(
  space &&
    catalogLayout(
      space.width,
      space.height,
      parseFloat(getComputedStyle(document.documentElement).fontSize),
      view,
      descendants,
    ),
);
const pageSize = $derived(layout?.limit);
const entries = $derived(currentPage?.entries ?? []);
const selectedIndex = $derived(location.entry ? entries.findIndex(({ item }) => item.key === location.entry) : -1);
const focusedEntry = $derived(inspected?.item.key === location.entry ? inspected : entries[selectedIndex]);
const rows = $derived(source ? entries.map(entryRow) : connection ? sources : connections);
const scan = catalogScan({
  sourceId: () => source?.id,
  reload: () => onreload(),
  report: (message) => (errorMessage = message),
});

onMount(() => {
  view = catalogViewPreference.read() ?? "grid";
  return catalogViewPreference.subscribe((value) => (view = value ?? "grid"));
});

$effect(() => {
  if (connectionId && !connection) untrack(() => void openSource("", "", true));
  else if (sourceId && !source) untrack(() => void openSource(connectionId, "", true));
});

$effect(() => {
  void sourceId;
  if (pendingSearch !== appliedSearch) query = appliedSearch;
});

$effect(() => {
  const text = query;
  if (!sourceId || text === appliedSearch) return;
  const timer = setTimeout(() => void submitSearch(text), 250);
  return () => clearTimeout(timer);
});

async function submitSearch(text: string) {
  if (!sourceId || text === appliedSearch || text === pendingSearch) return;
  pendingSearch = text;
  try {
    await navigate({ search: text, entry: "" }, true);
  } finally {
    if (pendingSearch === text) pendingSearch = undefined;
  }
}

$effect(() => {
  const next = browse;
  const limit = pageSize;
  return untrack(() => {
    const changed = activeBrowse !== next;
    if (changed) {
      const refresh = activeBrowse?.library?.id === next.library?.id && activeBrowse?.filters === next.filters;
      activeBrowse = next;
      anchor = 0;
      inspected = undefined;
      if (!refresh) currentPage = undefined;
      errorMessage = "";
    }
    if (!limit || next.library?.availability !== "available") return;
    if (changed || !currentPage) {
      void loadPage(0);
      return pageRequest.cancel;
    }
    const start = Math.floor(anchor / limit) * limit;
    const fits = !currentPage.nextCursor && currentPage.entries.length <= limit;
    if (start === currentPage.start && (currentPage.limit === limit || fits)) {
      currentPage = { ...currentPage, limit };
      paging = false;
      return pageRequest.cancel;
    }
    paging = true;
    const timer = setTimeout(() => void loadPage(start), 100);
    return () => {
      clearTimeout(timer);
      pageRequest.cancel();
    };
  });
});

async function loadPage(start: number, turn = false) {
  const { library, filters, pages } = browse;
  const limit = pageSize;
  if (!limit || !library) return;
  const id = library.id;
  const signal = pageRequest.start();
  loading = !currentPage;
  paging = !!currentPage;
  if (turn || !currentPage) errorMessage = "";
  invalidSearch = false;
  try {
    const result = await pages.read(
      start,
      limit,
      (limit, cursor) => getCatalog(id, { ...filters, cursor, limit }, { signal }),
      signal,
    );
    if (signal.aborted) return;
    if (turn) {
      anchor = result.start;
      inspected = focusedEntry;
    }
    currentPage = result;
    if (results) results.scrollTop = 0;
  } catch (cause) {
    if (!signal.aborted) {
      invalidSearch = !!(filters.search || filters.filter) && cause instanceof ApiRequestError && cause.status === 400;
      errorMessage = getErrorMessage(cause, "Catalog could not be loaded");
    }
  } finally {
    if (!signal.aborted) {
      loading = false;
      paging = false;
    }
  }
}

function navigate(change: Partial<CatalogLocation>, replace = false) {
  return goto(catalogUrl(page.url, { ...location, ...change }), { reset: false, replace });
}

function clearSearch() {
  query = "";
  void navigate({ search: "", filter: "", entry: "" }, true);
}

function openSource(connection: string, source = "", replace = false) {
  return navigate({ connection, source, path: [], descendants: false, search: "", filter: "", entry: "" }, replace);
}

function focusChoice(kind: "connection" | "source", id?: string) {
  const buttons = [...(viewport?.querySelectorAll<HTMLButtonElement>(`button[data-${kind}-id]`) ?? [])];
  (buttons.find((button) => button.getAttribute(`data-${kind}-id`) === id) ?? buttons[0])?.focus();
}

async function showConnections() {
  const previousId = connectionId;
  await openSource("");
  focusChoice("connection", previousId);
}

async function showSources() {
  const previousId = sourceId;
  await openSource(connectionId);
  focusChoice("source", previousId);
}

async function openRow(row: CatalogRow, trigger: HTMLButtonElement) {
  if (row.type === "entry") {
    inspectionTrigger = trigger;
    inspected = row.entry;
    await navigate({ entry: row.id });
  } else if (row.type === "connection") {
    await openSource(row.id);
    focusChoice("source");
  } else {
    await openSource(connectionId, row.id);
    toolbar?.querySelector<HTMLElement>('[aria-current="page"]')?.focus();
  }
}

$effect(() => {
  void view;
  if (!currentPage || selectedIndex < 0) return;
  anchor = currentPage.start + selectedIndex;
  const selected = viewport?.querySelector<HTMLButtonElement>('button[aria-pressed="true"]');
  if (selected) {
    inspectionTrigger = selected;
    selected.scrollIntoView({ block: "nearest" });
  }
});

async function closeDetails() {
  await navigate({ entry: "" }, true);
  inspected = undefined;
  if (inspectionTrigger?.isConnected) inspectionTrigger.focus();
  else results?.querySelector<HTMLButtonElement>("button[aria-pressed]")?.focus();
}

function escapeDetails(event: KeyboardEvent) {
  if (event.defaultPrevented || event.key !== "Escape" || !focusedEntry) return;
  if (event.target instanceof HTMLInputElement || event.target instanceof HTMLTextAreaElement) return;
  if (event.target === inspectionTrigger || inspector?.contains(event.target as Node)) void closeDetails();
}

function drillInto(entry: CatalogEntry) {
  if (!entry.hasChildren) return;
  const path = descendants ? entry.ancestors : location.path;
  void navigate({
    path: [...path, { key: entry.item.key, title: entryName(entry) }],
    ...(descendants ? { descendants: false, search: "", filter: "" } : {}),
    entry: "",
  });
}

function setDepth(length: number) {
  void navigate({ path: location.path.slice(0, length), entry: "" });
}

function changeView(value: string) {
  if (!isCatalogViewMode(value)) return;
  view = value;
  catalogViewPreference.write(value);
}
</script>

<svelte:window onkeydown={escapeDetails} />

{#snippet viewPicker()}
  <Tabs.Root
    class="shrink-0"
    onValueChange={changeView}
    value={view}
    variant="segmented"
  >
    <Tabs.List aria-label="Catalog view">
      <Tabs.Trigger
        aria-label="Grid view"
        value="grid"
      >
        <LayoutGrid
          aria-hidden="true"
          size={14}
        />
      </Tabs.Trigger>
      <Tabs.Trigger
        aria-label="List view"
        value="list"
      >
        <List
          aria-hidden="true"
          size={14}
        />
      </Tabs.Trigger>
    </Tabs.List>
  </Tabs.Root>
{/snippet}

{#if !connection && data.unavailable.length}
  <details class="page-gutter max-h-48 shrink-0 overflow-y-auto py-2 text-label text-text-secondary">
    <summary class="cursor-pointer">History for unavailable or unselected libraries</summary>
    {#each data.unavailable as entry (entry.source.id)}
      <div class="flex items-center justify-between gap-2 py-1">
        <span>
          {entry.connection.displayName} &middot; {entry.source.displayName} &middot; {entry.source.accountDisplayName}
        </span>
        <CatalogRecovery
          sourceId={entry.source.id}
          available={false}
        />
      </div>
    {/each}
  </details>
{/if}

{#if !data.sources.length}
  <EmptyState
    fill
    icon={Database}
    title="No sources selected"
    description="In Connections, select a library and choose Save and scan."
  >
    {#snippet actions()}<Button
        href={resolve("integrations/connections")}
        size="sm"
      >
        Manage connections<ArrowRight
          aria-hidden="true"
          size={14}
        />
      </Button>{/snippet}
  </EmptyState>
{:else}
  <PageToolbar label="Catalog navigation">
    <div
      bind:this={toolbar}
      class="flex min-h-8 min-w-0 items-center gap-2"
    >
      {#if connection}
        <CatalogTrail
          {crumbs}
          onback={() => crumbs.at(-2)?.select()}
        />
      {:else}
        <h2 class="control-group flex-1 text-label font-semibold">
          <Layers
            size={15}
            class="text-text-muted"
            aria-hidden="true"
          />Connections <Chip size="inline">{connections.length}</Chip>
        </h2>
      {/if}
      {#if source}
        <CatalogRecovery
          sourceId={source.id}
          available={source.availability === "available" && library?.connection.status === "ready"}
        />
        <CatalogScanButton
          name={source.displayName}
          scan={scan.active}
          busy={scan.busy}
          disabled={source.availability !== "available"}
          onscan={scan.start}
        />
      {:else}
        {@render viewPicker()}
      {/if}
    </div>
  </PageToolbar>
  {#if errorMessage && (currentPage || !source)}
    <Notice
      banner
      dismiss={{ label: "Dismiss catalog error", onclick: () => (errorMessage = "") }}
    >
      {errorMessage}
    </Notice>
  {/if}
  <div
    class={[
      "grid min-h-0 flex-1 grid-cols-1",
      focusedEntry
        ? "grid-rows-[minmax(min(20rem,60%),1fr)_minmax(0,1.3fr)] lg:grid-cols-[minmax(0,1fr)_min(46%,30rem)] lg:grid-rows-1"
        : "grid-rows-1",
    ]}
  >
    <section
      bind:this={viewport}
      class="page-gutter @container flex min-h-0 min-w-0 flex-col overflow-y-auto py-4 sm:py-5"
    >
      {#if source}
        <div
          role="region"
          aria-label="Catalog filters"
          class="mb-4 flex min-w-0 shrink-0 flex-wrap items-center gap-2"
        >
          {#key source.id}
            <CatalogSearch
              {source}
              text={query}
              filter={appliedFilter}
              onfilter={(filter) => void navigate({ filter, search: query, entry: "" })}
              oninput={(text) => (query = text)}
              onsubmit={() => void submitSearch(query)}
            />
          {/key}
          <FilterSwitch
            label="Flatten"
            checked={descendants}
            onCheckedChange={(checked) => void navigate({ descendants: checked, entry: "" })}
          />
          <div class="ml-auto flex">{@render viewPicker()}</div>
        </div>
      {/if}
      {#if !source}
        <CatalogListing
          {rows}
          {view}
          selected={location.entry}
          onopen={openRow}
          onbrowse={drillInto}
        />
      {:else if source.availability !== "available"}
        <EmptyState
          icon={Layers}
          role="alert"
          title="Library unavailable"
          description="Check whether this library is still listed in Connections."
        >
          {#snippet actions()}<Button
              href={resolve("integrations/connections")}
              size="sm"
            >
              Manage connections
            </Button>{/snippet}
        </EmptyState>
      {:else}
        <div
          bind:this={results}
          bind:contentRect={space}
          class="-m-1 min-h-0 min-w-0 flex-1 overflow-y-auto p-1"
        >
          {#if loading || !layout}
            <LoadingState label="Loading catalog&hellip;" />
          {:else if !currentPage && errorMessage}
            <UnavailableState
              title={invalidSearch ? "Check your search and filters" : "Catalog unavailable"}
              message={errorMessage}
              retryLabel={invalidSearch ? "Clear search" : "Retry"}
              retry={invalidSearch ? clearSearch : () => void loadPage(0)}
            />
          {:else if !rows.length && (options.search || options.filter)}
            <NoResults
              title="No matching entries"
              clearLabel="Clear search"
              onclear={clearSearch}
            />
          {:else if !rows.length}
            <EmptyState
              description="Scan this library to load entries."
              icon={Layers}
              title="No catalog entries"
            >
              {#snippet actions()}<Button
                  size="sm"
                  loading={scan.busy}
                  onclick={scan.start}
                  icon={ScanLine}
                >
                  Scan library
                </Button>{/snippet}
            </EmptyState>
          {:else}
            <CatalogListing
              {rows}
              {view}
              {layout}
              selected={location.entry}
              onopen={openRow}
              onbrowse={drillInto}
            />
          {/if}
        </div>
        <div class="mt-4 h-(--control-height-sm) shrink-0">
          {#if currentPage && (currentPage.start || currentPage.nextCursor)}
            {const { start, limit, nextCursor } = $derived(currentPage)}
            <Pagination
              label="Catalog pages"
              pageIndex={Math.floor(start / limit)}
              hasNext={!!nextCursor}
              loading={paging}
              onprevious={() => loadPage(Math.max(0, start - limit), true)}
              onnext={() => loadPage(start + limit, true)}
            />
          {/if}
        </div>
      {/if}
    </section>
    {#if focusedEntry && source}
      <aside
        bind:this={inspector}
        class="m-2 min-h-0 min-w-0 overflow-y-auto rounded-overlay border border-border-strong bg-surface-overlay shadow-xl sm:m-3 lg:ml-0"
      >
        {#key `${sourceId}:${location.entry}`}
          <CatalogDetails
            entry={focusedEntry}
            {sourceId}
            sourceName={source.displayName}
            images={artworkImages(focusedEntry.item.artwork, "landscape")}
            onclose={closeDetails}
            onbrowse={() => drillInto(focusedEntry)}
            onscan={scan.start}
            scanning={scan.busy}
          />
        {/key}
      </aside>
    {/if}
  </div>
{/if}
