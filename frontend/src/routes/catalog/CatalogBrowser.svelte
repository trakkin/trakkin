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
  DetailNavigation,
  EmptyState,
  FilterSwitch,
  IconButton,
  Inspector,
  LoadingState,
  NoResults,
  Notice,
  PageToolbar,
  Pagination,
  Tabs,
  Trail,
  UnavailableState,
} from "@trakkin/svelte";
import { joined } from "@trakkin/svelte/format";
import { onMount, untrack } from "svelte";
import type { CatalogEntry } from "#/lib/api/catalog.ts";
import { ApiRequestError, getErrorMessage } from "#/lib/api/client.ts";
import { getCatalog, type Item } from "#/lib/api/generated/client.ts";
import { latestRequest } from "#/lib/api/latest-request.ts";
import type { SourceDirectory } from "#/lib/api/source-directory.ts";
import { libraryName } from "#/lib/presentation/connections.ts";
import { CatalogPages, type CatalogWindow } from "#/routes/catalog/catalog-pages.ts";
import { catalogScan } from "#/routes/catalog/catalog-scan.svelte.ts";
import CatalogDetails from "#/routes/catalog/CatalogDetails.svelte";
import CatalogListing from "#/routes/catalog/CatalogListing.svelte";
import CatalogRecovery from "#/routes/catalog/CatalogRecovery.svelte";
import CatalogScanButton from "#/routes/catalog/CatalogScanButton.svelte";
import CatalogSearch from "#/routes/catalog/CatalogSearch.svelte";
import { connectionRows, entryName, entryRow, sourceRows, type CatalogRow } from "#/routes/catalog/listing.ts";
import { catalogUrl, readCatalogLocation, type CatalogLocation } from "#/routes/catalog/location.ts";
import { catalogLayout } from "#/routes/catalog/page-layout.ts";
import { type CatalogViewMode, catalogViewPreference, isCatalogViewMode } from "#/routes/catalog/preferences.ts";

type Props = { data: SourceDirectory; onreload: () => Promise<void> };

let { data, onreload }: Props = $props();

const pageRequest = latestRequest();
let query = $state("");
let currentPage = $state.raw<CatalogWindow>();
let inspected = $state.raw<CatalogEntry>();
let space = $state.raw<DOMRectReadOnly>();
let results = $state<HTMLDivElement>();
let viewport = $state<HTMLElement>();
let toolbar = $state<HTMLDivElement>();
let view = $state<CatalogViewMode>("grid");
let loading = $state(false);
let paging = $state(false);
let error = $state("");
let invalidSearch = $state(false);
const location = $derived(readCatalogLocation(page.url));
const connectionId = $derived(location.connection);
const sourceId = $derived(location.source);
const parent = $derived(location.path.at(-1)?.key);
const descendants = $derived(location.descendants);
const appliedSearch = $derived(location.search);
const appliedFilter = $derived(location.filter);
// Built from single values, so that selecting an entry doesn't load the page again.
const filters = $derived({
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
  { label: "Connections", onclick: showConnections },
  ...(connection ? [{ label: connection.name, onclick: showSources }] : []),
  ...(source ? [{ label: source.displayName, onclick: () => setDepth(0) }] : []),
  ...location.path.map(({ title }, index) => ({ label: title, onclick: () => setDepth(index + 1) })),
]);
const browse = $derived({ library: source, filters, pages: new CatalogPages() });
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
let pendingSearch: string | undefined;
let activeBrowse: typeof browse | undefined;
let inspectionTrigger: HTMLButtonElement | undefined;
let anchor = 0;
const scan = catalogScan({
  sourceId: () => source?.id,
  reload: () => onreload(),
  report: (message) => (error = message),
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

$effect(() => {
  const next = browse;
  const limit = pageSize;
  return untrack(() => {
    const changed = activeBrowse !== next;
    if (changed) {
      const refresh = activeBrowse?.library?.id === next.library?.id && activeBrowse?.filters === next.filters;
      activeBrowse = next;
      if (!refresh) {
        anchor = 0;
        inspected = undefined;
        currentPage = undefined;
      }
      error = "";
    }
    if (!limit || next.library?.availability !== "available") return;
    if (changed || !currentPage) {
      void loadPage(Math.floor(anchor / limit) * limit);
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

async function submitSearch(text: string) {
  if (!sourceId || text === appliedSearch || text === pendingSearch) return;
  pendingSearch = text;
  try {
    await navigate({ search: text, entry: "" }, true);
  } finally {
    if (pendingSearch === text) pendingSearch = undefined;
  }
}

async function loadPage(start: number, turn = false) {
  const { library, filters, pages } = browse;
  const limit = pageSize;
  if (!limit || !library) return;
  const id = library.id;
  const signal = pageRequest.start();
  loading = !currentPage;
  paging = !!currentPage;
  if (turn || !currentPage) error = "";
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
      error = getErrorMessage(cause, "Couldn't load the catalog.");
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

function updateItem(item: Item) {
  if (!currentPage || item.key !== location.entry) return;
  const update = (entry: CatalogEntry) => (entry.item.key === item.key ? { ...entry, item } : entry);
  currentPage = { ...currentPage, entries: entries.map(update) };
  if (inspected) inspected = update(inspected);
}

function selectEntry(index: number) {
  const entry = entries[index];
  if (!entry) return;
  inspected = entry;
  void navigate({ entry: entry.item.key }, true);
}

async function closeDetails() {
  await navigate({ entry: "" }, true);
  inspected = undefined;
  if (inspectionTrigger?.isConnected) inspectionTrigger.focus();
  else results?.querySelector<HTMLButtonElement>("button[aria-pressed]")?.focus();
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
          {joined(libraryName(entry), entry.source.accountDisplayName)}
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
    {#snippet actions()}
      <Button
        href={resolve("integrations/connections")}
        size="sm"
      >
        Manage connections<ArrowRight
          aria-hidden="true"
          size={14}
        />
      </Button>
    {/snippet}
  </EmptyState>
{:else}
  <PageToolbar label="Catalog navigation">
    <div
      bind:this={toolbar}
      class="flex min-h-8 min-w-0 items-center gap-1 sm:gap-2"
    >
      {#if connection}
        <Trail
          label="Catalog hierarchy"
          class="min-w-0"
          {crumbs}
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
  {#if error && (currentPage || !source)}
    <Notice
      banner
      dismiss={{ label: "Dismiss catalog error", onclick: () => (error = "") }}
    >
      {error}
    </Notice>
  {/if}
  <section
    bind:this={viewport}
    class="page-gutter @container flex min-h-0 min-w-0 flex-1 flex-col overflow-y-auto py-4 sm:py-5"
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
            onsubmit={() => submitSearch(query)}
          />
        {/key}
        <FilterSwitch
          label="Show all levels"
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
        {#snippet actions()}
          <Button
            href={resolve("integrations/connections")}
            size="sm"
          >
            Manage connections
          </Button>
        {/snippet}
      </EmptyState>
    {:else}
      <div
        bind:this={results}
        bind:contentRect={space}
        class="-m-1 min-h-0 min-w-0 flex-1 overflow-y-auto p-1"
      >
        {#if loading || !layout}
          <LoadingState label="Loading catalog&hellip;" />
        {:else if !currentPage && error}
          <UnavailableState
            title={invalidSearch ? "Check your search and filters" : "Catalog unavailable"}
            description={error}
            onretry={invalidSearch ? clearSearch : () => void loadPage(0)}
          />
        {:else if !rows.length && (filters.search || filters.filter)}
          <NoResults
            title="No matching entries"
            clearLabel="Clear search"
            onclear={clearSearch}
          />
        {:else if !rows.length && scan.busy}
          <LoadingState label={scan.active?.status === "queued" ? "Scan queued" : "Scanning library&hellip;"} />
        {:else if !rows.length}
          <EmptyState
            description="Scan this library to load entries."
            icon={Layers}
            title="No catalog entries"
          >
            {#snippet actions()}
              <Button
                size="sm"
                onclick={scan.start}
                icon={ScanLine}
              >
                Scan library
              </Button>
            {/snippet}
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
    <Inspector
      title={entryName(focusedEntry)}
      onclose={closeDetails}
      flush
    >
      {#snippet actions()}
        <DetailNavigation
          label="catalog item"
          position={selectedIndex}
          total={entries.length}
          disabled={paging}
          onprevious={selectedIndex > 0 ? () => selectEntry(selectedIndex - 1) : undefined}
          onnext={selectedIndex + 1 < entries.length ? () => selectEntry(selectedIndex + 1) : undefined}
        />
        <IconButton
          label="Scan source"
          title="Scan catalog and state"
          loading={scan.busy}
          icon={ScanLine}
          onclick={scan.start}
          size="sm"
        />
      {/snippet}
      {#key `${sourceId}:${location.entry}`}
        <CatalogDetails
          entry={focusedEntry}
          {sourceId}
          sourceName={source.displayName}
          onchanged={updateItem}
          onbrowse={() => drillInto(focusedEntry)}
        />
      {/key}
    </Inspector>
  {/if}
{/if}
