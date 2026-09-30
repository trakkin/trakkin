<script lang="ts">
import { ApiRequestError, getErrorMessage } from "$/lib/api/client";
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
} from "$/lib/api/generated/client";
import { latestRequest } from "$/lib/api/latest-request";
import MappingNavigation from "$/routes/mappings/MappingNavigation.svelte";
import MappingSourceEditor from "$/routes/mappings/sources/MappingSourceEditor.svelte";
import MappingSourceRow from "$/routes/mappings/sources/MappingSourceRow.svelte";
import { GitFork, ListOrdered, Plus } from "@lucide/svelte";
import { AlertDialog, Button, EmptyState, LoadingState, Notice, PageFrame, UnavailableState } from "@trakkin/svelte";
import { onDestroy, onMount } from "svelte";

let sources = $state<MappingSource[]>([]);
let fingerprint = $state("");
let loading = $state<"manual" | "poll" | undefined>("manual");
let busy = $state(false);
let errorMessage = $state("");
let loadError = $state("");
let editorOpen = $state(false);
let editing = $state<MappingSource>();
let removeTarget = $state<MappingSource>();
let removeOpen = $state(false);
let removeError = $state("");
let pollTimer: ReturnType<typeof setInterval>;
let exportUrl: string | undefined;
let returnFocus: HTMLElement | undefined;
const loads = latestRequest();
const lifecycle = new AbortController();

onMount(() => {
  void load();
  pollTimer = setInterval(() => {
    if (!busy && !loading && !editorOpen && !removeOpen && document.visibilityState === "visible") void load(true);
  }, 2000);
});
onDestroy(() => {
  clearInterval(pollTimer);
  lifecycle.abort();
  if (exportUrl) URL.revokeObjectURL(exportUrl);
});

function message(error: unknown): string {
  return getErrorMessage(error, "Mapping sources are unavailable");
}
async function load(silent = false): Promise<void> {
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
  } catch (error) {
    if (!signal.aborted) loadError = message(error);
  } finally {
    if (!signal.aborted) loading = undefined;
  }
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
  busy = true;
  errorMessage = "";
  try {
    const options = { signal: lifecycle.signal };
    if (id) await updateMappingSource(id, input, options);
    else await createMappingSource(input, options);
    await load();
  } catch (error) {
    if (error instanceof ApiRequestError && error.code === "mappings_changed") await load(true);
    throw error;
  } finally {
    busy = false;
  }
}

async function toggle(source: MappingSource, checked: boolean): Promise<void> {
  if (!fingerprint || busy) return;
  busy = true;
  errorMessage = "";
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
  busy = true;
  errorMessage = "";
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

async function move(source: MappingSource, offset: number): Promise<void> {
  if (!fingerprint || busy) return;
  const previous = sources;
  const index = previous.findIndex(({ id }) => id === source.id);
  const ordered = [...previous];
  ordered.splice(index + offset, 0, ...ordered.splice(index, 1));
  busy = true;
  errorMessage = "";
  sources = ordered;
  try {
    await orderMappingSources(
      { sourceIds: ordered.map(({ id }) => id), expectedFingerprint: fingerprint },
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

function confirmRemove(source: MappingSource): void {
  if (!fingerprint || busy) return;
  rememberFocus();
  returnFocus = document.getElementById(`source-actions-${source.id}`) ?? returnFocus;
  removeTarget = source;
  removeError = "";
  removeOpen = true;
}

async function remove(): Promise<void> {
  if (!fingerprint || !removeTarget || busy) return;
  busy = true;
  errorMessage = "";
  removeError = "";
  try {
    await deleteMappingSource(removeTarget.id, { expectedFingerprint: fingerprint }, { signal: lifecycle.signal });
    await load();
    busy = false;
    removeOpen = false;
  } catch (error) {
    removeError = message(error);
    if (error instanceof ApiRequestError && error.code === "mappings_changed") await load(true);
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
    disabled: busy,
    onclick: () => void load(),
  }}
>
  {#snippet actions()}
    <Button
      disabled={busy || !fingerprint}
      id="add-mapping-source"
      onclick={() => edit()}
      icon={Plus}>Add source</Button
    >
  {/snippet}
  <MappingNavigation />
  {#if fingerprint && (errorMessage || loadError)}<Notice banner>{errorMessage || loadError}</Notice>{/if}
  {#if loading && !fingerprint}
    <LoadingState label="Loading sources&hellip;" />
  {:else if fingerprint}
    <div class="min-h-0 flex-1 overflow-y-auto">
      <section aria-label="Mapping source priority">
        {#if sources.length > 1}
          <div
            class="page-gutter flex flex-wrap items-center gap-x-3 gap-y-1 border-b border-border-subtle py-2 text-meta text-text-muted"
          >
            <span class="flex items-center gap-1.5 font-medium text-text-secondary"
              ><ListOrdered
                size={14}
                aria-hidden="true"
              />Priority</span
            >
            <span>Higher sources take precedence</span>
            <span class="ml-auto tabular-nums"
              >{sources.filter((source) => source.enabled).length} of {sources.length} in use</span
            >
          </div>
        {/if}
        <ul
          aria-label="Mapping sources"
          class="divide-y divide-border-subtle"
        >
          {#each sources as source, index (source.id)}
            <MappingSourceRow
              {source}
              {busy}
              priority={sources.length > 1 ? index + 1 : undefined}
              last={index === sources.length - 1}
              onToggle={(checked) => void toggle(source, checked)}
              onMove={(offset) => void move(source, offset)}
              onRefresh={() => void refresh(source)}
              onEdit={() => edit(source)}
              onRemove={() => confirmRemove(source)}
              onExport={() => void exportLocal()}
            />
          {/each}
        </ul>
        {#if !sources.some((source) => source.kind === "git")}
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
                icon={Plus}>Add Git source</Button
              >{/snippet}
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
