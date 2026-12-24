<script lang="ts">
import GitFork from "@lucide/svelte/icons/git-fork";
import ListOrdered from "@lucide/svelte/icons/list-ordered";
import Plus from "@lucide/svelte/icons/plus";
import {
  AlertDialog,
  Button,
  EmptyState,
  LoadingState,
  NoResults,
  Notice,
  PageFrame,
  SearchToolbar,
  Select,
  UnavailableState,
} from "@trakkin/svelte";
import { onDestroy, onMount, tick } from "svelte";
import { dragHandleZone, SOURCES, TRIGGERS, type DndEvent } from "svelte-dnd-action";
import { fromAction } from "svelte/attachments";
import { ApiRequestError, getErrorMessage } from "#/lib/api/client.ts";
import {
  createMappingSource,
  deleteMappingSource,
  exportLocalMappings,
  type MappingSourceResponse as MappingSource,
  type SaveMappingSourceRequest as SaveMappingSourceInput,
  mappingSources as getMappingSources,
  orderMappingSources,
  refreshMappingSource,
  setMappingSourceEnabled,
  updateMappingSource,
} from "#/lib/api/generated/client.ts";
import { latestRequest } from "#/lib/api/latest-request.ts";
import { onCreateAction } from "#/lib/utils/create-action.svelte.ts";
import MappingNavigation from "#/routes/mappings/MappingNavigation.svelte";
import MappingSourceEditor from "#/routes/mappings/sources/MappingSourceEditor.svelte";
import MappingSourceRow from "#/routes/mappings/sources/MappingSourceRow.svelte";

let sources = $state<MappingSource[]>([]);
let fingerprint = $state("");
let loading = $state<"manual" | "poll" | undefined>("manual");
let search = $state("");
let statusFilter = $state("all");
const statuses = [
  { value: "all", label: "All sources" },
  { value: "enabled", label: "In use" },
  { value: "disabled", label: "Not in use" },
  { value: "issues", label: "Needs attention" },
];
const needle = $derived(search.trim().toLocaleLowerCase());
const filtered = $derived(!!needle || statusFilter !== "all");
const visibleSources = $derived(
  filtered
    ? sources.filter(
        (source) =>
          (statusFilter === "all" ||
            (statusFilter === "enabled" && source.enabled) ||
            (statusFilter === "disabled" && !source.enabled) ||
            (statusFilter === "issues" && source.enabled && !!source.lastError)) &&
          [source.displayName, source.url, source.branch, source.kind].join(" ").toLocaleLowerCase().includes(needle),
      )
    : sources,
);
const reorderable = $derived(!filtered && sources.length > 1);
const priorities = $derived(new Map(sources.map((source, index) => [source.id, index + 1])));
let busy = $state(false);
let dragSession = $state<{ sources: MappingSource[]; fingerprint: string; cancelled: boolean }>();
let dragging = $derived(dragSession !== undefined);
let errorMessage = $state("");
let loadError = $state("");
let editorOpen = $state(false);
let editing = $state<MappingSource>();
let removeTarget = $state<MappingSource>();
let removeFingerprint = $state("");
let removeOpen = $state(false);
let removeError = $state("");
let pollTimer: ReturnType<typeof setInterval>;
let exportUrl: string | undefined;
let returnFocus: HTMLElement | undefined;
const loads = latestRequest();
const lifecycle = new AbortController();

onCreateAction(
  () => !!fingerprint && !busy,
  () => edit(),
);

onMount(() => {
  void load();
  pollTimer = setInterval(() => {
    if (!busy && !dragging && !loading && !editorOpen && !removeOpen && document.visibilityState === "visible")
      void load(true);
  }, 2000);
});
onDestroy(() => {
  clearInterval(pollTimer);
  lifecycle.abort();
  if (exportUrl) URL.revokeObjectURL(exportUrl);
});

function clearFilters() {
  search = "";
  statusFilter = "all";
}

function message(error: unknown): string {
  return getErrorMessage(error, "Mapping sources are unavailable");
}
async function load(silent = false): Promise<string | undefined> {
  if (silent && loading) return;
  const signal = loads.start(lifecycle.signal);
  loading = silent ? "poll" : "manual";
  if (!silent) {
    errorMessage = "";
  }
  try {
    const snapshot = await getMappingSources({ signal });
    if (signal.aborted) return;
    fingerprint = snapshot.fingerprint;
    sources = snapshot.sources;
    loadError = "";
    return snapshot.fingerprint;
  } catch (error) {
    if (!signal.aborted) loadError = message(error);
  } finally {
    if (!signal.aborted) loading = undefined;
  }
}

function beginMutation(): void {
  loads.cancel();
  loading = undefined;
  busy = true;
  errorMessage = "";
}

async function reportFailure(error: unknown): Promise<void> {
  if (lifecycle.signal.aborted) return;
  if (error instanceof ApiRequestError && error.code === "mappings_changed") await load();
  errorMessage = message(error);
}

function rememberFocus(): void {
  returnFocus = document.activeElement instanceof HTMLElement ? document.activeElement : undefined;
}
function restoreFocus(event: Event): void {
  event.preventDefault();
  (returnFocus?.isConnected ? returnFocus : document.getElementById("add-mapping-source"))?.focus();
}

function edit(source?: MappingSource): void {
  if (!fingerprint || busy) return;
  rememberFocus();
  if (source) returnFocus = document.getElementById(`source-actions-${source.id}`) ?? returnFocus;
  editing = source;
  editorOpen = true;
}

async function save(input: SaveMappingSourceInput, id?: string): Promise<void> {
  if (busy) throw new Error("Another mapping source operation is in progress");
  beginMutation();
  try {
    const options = { signal: lifecycle.signal };
    if (id) await updateMappingSource(id, input, options);
    else await createMappingSource(input, options);
    await load();
  } finally {
    busy = false;
  }
}

async function toggle(source: MappingSource, checked: boolean): Promise<void> {
  if (!fingerprint || busy) return;
  beginMutation();
  sources = sources.map((candidate) => (candidate.id === source.id ? { ...source, enabled: checked } : candidate));
  try {
    await setMappingSourceEnabled(
      source.id,
      { enabled: checked, expectedFingerprint: fingerprint },
      { signal: lifecycle.signal },
    );
    await load();
  } catch (error) {
    sources = sources.map((candidate) => (candidate.id === source.id ? source : candidate));
    await reportFailure(error);
  } finally {
    busy = false;
  }
}

async function refresh(source: MappingSource): Promise<void> {
  if (!fingerprint || busy) return;
  beginMutation();
  try {
    await refreshMappingSource(source.id, { expectedFingerprint: fingerprint }, { signal: lifecycle.signal });
    await load();
  } catch (error) {
    await reportFailure(error);
  } finally {
    busy = false;
  }
}

async function exportLocal(): Promise<void> {
  if (busy) return;
  busy = true;
  errorMessage = "";
  try {
    const response = await exportLocalMappings({ signal: lifecycle.signal });
    const content = await response.blob();
    if (exportUrl) URL.revokeObjectURL(exportUrl);
    exportUrl = URL.createObjectURL(content);
    const anchor = document.createElement("a");
    anchor.href = exportUrl;
    anchor.download = "local.trk";
    anchor.click();
  } catch (error) {
    if (!lifecycle.signal.aborted) errorMessage = getErrorMessage(error, "Local mappings could not be exported");
  } finally {
    busy = false;
  }
}

function considerOrder(event: CustomEvent<DndEvent<MappingSource>>): void {
  const { items, info } = event.detail;
  if (info.trigger === TRIGGERS.DRAG_STARTED) {
    dragSession = { sources, fingerprint, cancelled: false };
    loads.cancel();
    loading = undefined;
  }
  sources = items;
  if (info.trigger === TRIGGERS.DRAG_STOPPED) void finishOrder(items, info.id);
}

function finalizeOrder(event: CustomEvent<DndEvent<MappingSource>>): void {
  const { items, info } = event.detail;
  sources = items;
  if (info.source === SOURCES.POINTER) {
    if (info.trigger === TRIGGERS.DROPPED_OUTSIDE_OF_ANY && dragSession) dragSession.cancelled = true;
    void finishOrder(items, info.id);
  }
}

async function finishOrder(items: MappingSource[], id: string): Promise<void> {
  const session = dragSession;
  dragSession = undefined;
  if (!session) return;
  const previous = session.sources;
  const ordered = items.map((source) => source.id);
  const unchanged = previous.every((source, index) => source.id === ordered[index]);
  if (session.cancelled || unchanged || ordered.length !== previous.length) {
    sources = previous;
  } else {
    beginMutation();
    try {
      await orderMappingSources(
        { sourceIds: ordered, expectedFingerprint: session.fingerprint },
        { signal: lifecycle.signal },
      );
      await load();
    } catch (error) {
      sources = previous;
      await reportFailure(error);
    } finally {
      busy = false;
    }
  }
  await tick();
  document.getElementById(`source-drag-${id}`)?.focus();
}

function confirmRemove(source: MappingSource): void {
  if (!fingerprint || busy) return;
  rememberFocus();
  returnFocus = document.getElementById(`source-actions-${source.id}`) ?? returnFocus;
  removeTarget = source;
  removeFingerprint = fingerprint;
  removeError = "";
  removeOpen = true;
}

async function remove(): Promise<void> {
  if (!removeFingerprint || !removeTarget || busy) return;
  beginMutation();
  removeError = "";
  try {
    await deleteMappingSource(
      removeTarget.id,
      { expectedFingerprint: removeFingerprint },
      { signal: lifecycle.signal },
    );
    await load();
    busy = false;
    removeOpen = false;
  } catch (error) {
    removeError = message(error);
    if (error instanceof ApiRequestError && error.code === "mappings_changed") {
      await load(true);
      removeFingerprint = fingerprint;
    }
  } finally {
    busy = false;
  }
}
</script>

<PageFrame
  title="Mappings"
  documentTitle="Mapping sources"
  refresh={{
    label: "Reload sources",
    busy: loading === "manual",
    disabled: busy || dragging,
    onclick: () => void load(),
  }}
>
  <MappingNavigation />
  {#if fingerprint && (errorMessage || loadError)}<Notice banner>{errorMessage || loadError}</Notice>{/if}
  {#if loading && !fingerprint}
    <LoadingState label="Loading sources&hellip;" />
  {:else if fingerprint}
    <SearchToolbar
      label="Mapping source filters"
      searchLabel="Search sources"
      bind:value={search}
      disabled={dragging}
    >
      {#snippet filters()}
        <Select
          ariaLabel="Source status"
          class="min-w-0 flex-1 sm:w-40 sm:flex-none"
          items={statuses}
          bind:value={statusFilter}
          disabled={dragging}
        />
      {/snippet}
      {#snippet actions()}
        <Button
          disabled={busy || dragging}
          id="add-mapping-source"
          onclick={() => edit()}
          icon={Plus}
        >
          Add source
        </Button>
      {/snippet}
    </SearchToolbar>
    <div class="min-h-0 flex-1 overflow-y-auto">
      <section aria-label="Mapping source priority">
        {#if visibleSources.length && sources.length > 1}
          <div
            class="page-gutter flex flex-wrap items-center gap-x-3 gap-y-1 border-b border-border-subtle py-2 text-meta text-text-muted"
          >
            <span class="flex items-center gap-1.5 font-medium text-text-secondary">
              <ListOrdered
                size={14}
                aria-hidden="true"
              />Priority
            </span>
            {#if filtered}
              <button
                type="button"
                class="cursor-pointer text-accent hover:underline"
                onclick={clearFilters}
              >
                Clear filters to reorder
              </button>
            {:else}
              <span id="mapping-priority-help">
                Drag to reorder<span class="hidden sm:inline"> &middot; Higher sources take precedence</span><span
                  class="sr-only"
                >
                  . Press Enter, use the arrow keys, then Enter to save or Escape to cancel.
                </span>
              </span>
            {/if}
            <span class="ml-auto tabular-nums">
              {sources.filter((source) => source.enabled).length} of {sources.length} in use
            </span>
          </div>
        {/if}
        {#if visibleSources.length}
          <ul
            aria-label="Mapping sources"
            class="divide-y divide-border-subtle"
            {@attach fromAction(dragHandleZone, () => ({
              items: visibleSources,
              type: "mapping-sources",
              dragDisabled: busy || editorOpen || removeOpen || !reorderable,
              dropFromOthersDisabled: true,
              dropTargetStyle: {},
              flipDurationMs: 0,
              dropAnimationDisabled: true,
              delayTouchStart: true,
            }))}
            onconsider={considerOrder}
            onfinalize={finalizeOrder}
            onkeydowncapture={(event) => {
              if (dragSession && event.key === "Escape") dragSession.cancelled = true;
            }}
          >
            {#each visibleSources as source (source.id)}
              <MappingSourceRow
                {source}
                {busy}
                {reorderable}
                priority={sources.length > 1 ? priorities.get(source.id) : undefined}
                sorting={dragging}
                onToggle={(checked) => void toggle(source, checked)}
                onRefresh={() => void refresh(source)}
                onEdit={() => edit(source)}
                onRemove={() => confirmRemove(source)}
                onExport={() => void exportLocal()}
              />
            {/each}
          </ul>
        {:else if filtered}
          <NoResults
            title="No matching sources"
            onclear={clearFilters}
          />
        {/if}
        {#if !filtered && !sources.some((source) => source.kind === "git")}
          <EmptyState
            class="border-t border-border-subtle"
            icon={GitFork}
            title="No shared mapping sources"
            description="Add a Git repository to follow a branch. Trakkin will check it for new mappings."
          >
            {#snippet actions()}<Button
                size="sm"
                disabled={busy}
                onclick={() => edit()}
                icon={Plus}
              >
                Add Git source
              </Button>{/snippet}
          </EmptyState>
        {/if}
      </section>
    </div>
  {:else}
    <UnavailableState
      title="Sources unavailable"
      message={loadError || errorMessage}
      retry={() => void load()}
    />
  {/if}
</PageFrame>

<MappingSourceEditor
  bind:open={editorOpen}
  source={editing}
  {fingerprint}
  onsave={save}
  onreload={() => load(true)}
  onrestorefocus={restoreFocus}
/>

<AlertDialog.Root bind:open={removeOpen}>
  <AlertDialog.Confirm
    title={`Remove ${removeTarget?.displayName}?`}
    confirmLabel="Remove"
    {busy}
    error={removeError}
    onconfirm={remove}
    onCloseAutoFocus={restoreFocus}
  >
    Trakkin will remove mappings it imported from this source and keep your local edits.
  </AlertDialog.Confirm>
</AlertDialog.Root>
