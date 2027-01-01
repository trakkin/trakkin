<script lang="ts">
import { goto } from "$app/navigation";
import { resolve } from "$app/paths";
import { page } from "$app/state";
import Cable from "@lucide/svelte/icons/cable";
import LayoutGrid from "@lucide/svelte/icons/layout-grid";
import Library from "@lucide/svelte/icons/library";
import List from "@lucide/svelte/icons/list";
import ScanLine from "@lucide/svelte/icons/scan-line";
import {
  Button,
  Chip,
  DetailNavigation,
  Disclosure,
  EmptyState,
  FilterSwitch,
  IconButton,
  Inspector,
  LoadingState,
  NoResults,
  Notice,
  PageToolbar,
  Pagination,
  SectionHeading,
  Tabs,
  Trail,
  UnavailableState,
} from "@trakkin/svelte";
import { joined } from "@trakkin/svelte/format";
import { onMount, untrack } from "svelte";
import { ApiRequestError, getErrorMessage } from "#/lib/api/client.ts";
import { listItems, type CatalogEntry, type Item } from "#/lib/api/generated/client.ts";
import { latestRequest } from "#/lib/api/latest-request.ts";
import type { LibraryDirectory } from "#/lib/api/library-directory.ts";
import { libraryName } from "#/lib/presentation/connections.ts";
import CatalogDetails from "#/routes/catalog/CatalogDetails.svelte";
import CatalogListing from "#/routes/catalog/CatalogListing.svelte";
import CatalogRecovery from "#/routes/catalog/CatalogRecovery.svelte";
import CatalogScanButton from "#/routes/catalog/CatalogScanButton.svelte";
import CatalogSearch from "#/routes/catalog/CatalogSearch.svelte";
import { connectionRows, entryName, entryRow, libraryRows, type CatalogRow } from "#/routes/catalog/listing.ts";
import { catalogUrl, readCatalogLocation, type CatalogLocation } from "#/routes/catalog/location.ts";
import { catalogLayout } from "#/routes/catalog/page-layout.ts";
import { CatalogPages, type CatalogWindow } from "#/routes/catalog/pages.ts";
import { type CatalogViewMode, catalogViewPreference, isCatalogViewMode } from "#/routes/catalog/preferences.ts";
import { catalogScan } from "#/routes/catalog/scan.svelte.ts";

type Props = { data: LibraryDirectory; onreload: () => Promise<void> };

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
const libraryId = $derived(location.library);
const parent = $derived(location.path.at(-1)?.key);
const descendants = $derived(location.descendants);
const appliedSearch = $derived(location.search);
const appliedFilter = $derived(location.filter);
// Selecting an entry changes the URL but must not reload the page.
const filters = $derived({
  parent,
  search: appliedSearch.trim() || undefined,
  filter: appliedFilter || undefined,
  descendants: descendants || undefined,
});
const connections = $derived(connectionRows(data.libraries));
const connection = $derived(connections.find((row) => row.id === connectionId));
const libraries = $derived(data.libraries.filter((entry) => entry.connection.id === connectionId));
const choices = $derived(libraryRows(libraries));
const selectedLibrary = $derived(libraries.find((entry) => entry.library.id === libraryId));
const library = $derived(selectedLibrary?.library);
const crumbs = $derived([
  { label: "Connections", onclick: showConnections },
  ...(connection ? [{ label: connection.name, onclick: showLibraries }] : []),
  ...(library ? [{ label: library.displayName, onclick: () => setDepth(0) }] : []),
  ...location.path.map(({ title }, index) => ({ label: title, onclick: () => setDepth(index + 1) })),
]);
const browse = $derived({ library, filters, pages: new CatalogPages() });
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
const rows = $derived(library ? entries.map(entryRow) : connection ? choices : connections);
let pendingSearch: string | undefined;
let activeBrowse: typeof browse | undefined;
let inspectionTrigger: HTMLButtonElement | undefined;
let anchor = 0;
const scan = catalogScan({
  libraryId: () => library?.id,
  reload: () => onreload(),
  report: (message) => (error = message),
});

onMount(() => {
  view = catalogViewPreference.read() ?? "grid";
  return catalogViewPreference.subscribe((value) => (view = value ?? "grid"));
});

$effect(() => {
  if (connectionId && !connection) untrack(() => void openLibrary("", "", true));
  else if (libraryId && !library) untrack(() => void openLibrary(connectionId, "", true));
});

$effect(() => {
  void libraryId;
  if (pendingSearch !== appliedSearch) query = appliedSearch;
});

$effect(() => {
  const text = query;
  if (!libraryId || text === appliedSearch) return;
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
  if (!libraryId || text === appliedSearch || text === pendingSearch) return;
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
      (limit, cursor) => listItems(id, { ...filters, cursor, limit }, { signal }),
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

function openLibrary(connection: string, library = "", replace = false) {
  return navigate({ connection, library, path: [], descendants: false, search: "", filter: "", entry: "" }, replace);
}

function focusChoice(kind: "connection" | "library", id?: string) {
  const buttons = [...(viewport?.querySelectorAll<HTMLButtonElement>(`button[data-${kind}-id]`) ?? [])];
  (buttons.find((button) => button.getAttribute(`data-${kind}-id`) === id) ?? buttons[0])?.focus();
}

async function showConnections() {
  const previousId = connectionId;
  await openLibrary("");
  focusChoice("connection", previousId);
}

async function showLibraries() {
  const previousId = libraryId;
  await openLibrary(connectionId);
  focusChoice("library", previousId);
}

async function openRow(row: CatalogRow, trigger: HTMLButtonElement) {
  if (row.type === "entry") {
    inspectionTrigger = trigger;
    inspected = row.entry;
    await navigate({ entry: row.id });
  } else if (row.type === "connection") {
    await openLibrary(row.id);
    focusChoice("library");
  } else {
    await openLibrary(connectionId, row.id);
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
  <Disclosure
    label="History for unavailable or unselected libraries"
    class="page-gutter max-h-48 shrink-0 overflow-y-auto py-2 text-label text-text-secondary"
  >
    {#each data.unavailable as entry (entry.library.id)}
      <div class="flex items-center justify-between gap-2 py-1">
        <span>
          {joined(libraryName(entry), entry.library.accountDisplayName)}
        </span>
        <CatalogRecovery
          libraryId={entry.library.id}
          available={false}
        />
      </div>
    {/each}
  </Disclosure>
{/if}

{#if !data.libraries.length}
  <EmptyState
    fill
    icon={Library}
    title="No libraries selected"
    description="In Connections, select a library and choose Save and scan."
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
        <SectionHeading
          icon={Cable}
          class="flex-1"
        >
          Connections <Chip size="xs">{connections.length}</Chip>
        </SectionHeading>
      {/if}
      {#if library}
        <CatalogRecovery
          libraryId={library.id}
          available={library.availability === "available" && selectedLibrary?.connection.status === "ready"}
        />
        <CatalogScanButton
          name={library.displayName}
          scan={scan.active}
          busy={scan.busy}
          disabled={library.availability !== "available"}
          onscan={scan.start}
        />
      {:else}
        {@render viewPicker()}
      {/if}
    </div>
  </PageToolbar>
  {#if error && (currentPage || !library)}
    <Notice
      banner
      dismiss={{ label: "Dismiss catalog error", onclick: () => (error = "") }}
    >
      {error}
    </Notice>
  {/if}
  <section
    bind:this={viewport}
    class="page-gutter @container flex min-h-0 min-w-0 flex-1 flex-col overflow-y-auto py-(--section-gap)"
  >
    {#if library}
      <div
        role="region"
        aria-label="Catalog filters"
        class="mb-4 flex min-w-0 shrink-0 flex-wrap items-center gap-2"
      >
        {#key library.id}
          <CatalogSearch
            {library}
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
    {#if !library}
      <CatalogListing
        {rows}
        {view}
        selected={location.entry}
        onopen={openRow}
        onbrowse={drillInto}
      />
    {:else if library.availability !== "available"}
      <EmptyState
        icon={Library}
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
        {:else if !currentPage && invalidSearch}
          <NoResults
            title="Check your search and filters"
            description={error}
            clearLabel="Clear search"
            onclear={clearSearch}
          />
        {:else if !currentPage && error}
          <UnavailableState
            title="Catalog unavailable"
            description={error}
            onretry={() => void loadPage(0)}
          />
        {:else if !rows.length && (filters.search || filters.filter)}
          <NoResults
            title="No matching entries"
            clearLabel="Clear search"
            onclear={clearSearch}
          />
        {:else if !rows.length && scan.busy}
          <LoadingState label={scan.active?.status === "queued" ? "Waiting to scan\u2026" : "Scanning library\u2026"} />
        {:else if !rows.length}
          <EmptyState
            description="Scan this library to load entries."
            icon={Library}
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
  {#if focusedEntry && library}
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
          label="Scan library"
          loading={scan.busy}
          icon={ScanLine}
          onclick={scan.start}
          size="sm"
        />
      {/snippet}
      {#key `${libraryId}:${location.entry}`}
        <CatalogDetails
          entry={focusedEntry}
          {libraryId}
          libraryName={library.displayName}
          onchanged={updateItem}
          onbrowse={() => drillInto(focusedEntry)}
        />
      {/key}
    </Inspector>
  {/if}
{/if}
