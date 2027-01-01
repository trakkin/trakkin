<script lang="ts">
import Library from "@lucide/svelte/icons/library";
import RefreshCw from "@lucide/svelte/icons/refresh-cw";
import ScanLine from "@lucide/svelte/icons/scan-line";
import { AlertDialog, Button, CheckboxField, EmptyState, LoadingState, Notice, SectionHeading } from "@trakkin/svelte";
import { countLabel } from "@trakkin/svelte/format";
import { onDestroy } from "svelte";
import { waitForScan, requireCompletedScan } from "#/lib/api/catalog.ts";
import { ApiRequestError, getErrorMessage } from "#/lib/api/client.ts";
import type { ConnectionSource } from "#/lib/api/connections.ts";
import { latestScan, selectConnectionSources } from "#/lib/api/generated/client.ts";
import { latestRequest } from "#/lib/api/latest-request.ts";
import SectionSaveActions from "#/lib/components/SectionSaveActions.svelte";
import { focusReturn } from "#/lib/state/focus.ts";
import ConnectionSourceRow from "#/routes/integrations/connections/ConnectionSourceRow.svelte";

type Props = {
  connectionId: string;
  sources: ConnectionSource[];
  discovering: boolean;
  ondiscover: () => void;
  oncancel?: () => void;
  onsaved: (sources: ConnectionSource[]) => void;
};

let { connectionId, sources, discovering, ondiscover, oncancel, onsaved }: Props = $props();

const lifetime = new AbortController();
const scans = latestRequest();
const focus = focusReturn();
let edits = $state.raw<Map<string, boolean>>(new Map());
let busy = $state(false);
let error = $state("");
let saved = $state(false);
let scanning = $state(false);
let progress = $state("");
let confirming = $state(false);
let pending = $state<{ ids: string[]; scan: boolean; impact: string }>();
const selectedIds = $derived(
  new Set(sources.filter((source) => edits.get(source.id) ?? source.included).map((source) => source.id)),
);
const dirty = $derived(sources.some((source) => source.included !== selectedIds.has(source.id)));
const allSelected = $derived(sources.length > 0 && selectedIds.size === sources.length);
const locked = $derived(busy || discovering);

onDestroy(() => lifetime.abort());

/** Leaves out `included` to go back to what is saved. */
function select(group: ConnectionSource[], included?: boolean) {
  const next = new Map(edits);
  for (const source of group) {
    if (included === undefined || source.included === included) next.delete(source.id);
    else next.set(source.id, included);
  }
  scans.cancel();
  edits = next;
  error = "";
  saved = false;
  progress = "";
}

async function save(scan: boolean) {
  if (locked) return;
  focus.remember();
  busy = true;
  scanning = scan;
  error = "";
  saved = false;
  progress = "";
  const ids = [...selectedIds];
  try {
    await persist(ids, scan, false);
  } catch (cause) {
    if (lifetime.signal.aborted) return;
    if (cause instanceof ApiRequestError && cause.code === "source_selection_confirmation_required") {
      pending = { ids, scan, impact: cause.message };
      confirming = true;
    } else {
      error = getErrorMessage(cause, "Couldn't save the library selection.");
    }
  } finally {
    if (!lifetime.signal.aborted) busy = false;
  }
}

async function persist(ids: string[], scan: boolean, confirmed: boolean) {
  scans.cancel();
  const updated = await selectConnectionSources(
    connectionId,
    { sourceIds: ids, confirmSynchronizationImpact: confirmed, scan },
    { signal: lifetime.signal },
  );
  if (lifetime.signal.aborted) return;
  confirming = false;
  edits = new Map();
  onsaved(updated);
  saved = true;
  if (!scan) return;
  const selected = updated.filter((source) => source.included && source.availability === "available");
  void followScans(selected, scans.start(lifetime.signal));
}

async function followScans(selected: ConnectionSource[], signal: AbortSignal) {
  const failures: string[] = [];
  for (const [index, source] of selected.entries()) {
    if (signal.aborted) return;
    progress = `Scanning in the background. ${index} of ${selected.length} finished.`;
    try {
      const queued = await latestScan(source.id, { signal });
      if (!queued) throw new Error("Couldn't find the queued scan.");
      const result = await waitForScan(queued, signal);
      requireCompletedScan(result);
    } catch (cause) {
      if (signal.aborted) return;
      failures.push(`${source.displayName}: ${getErrorMessage(cause, "the scan failed")}`);
    }
  }
  if (signal.aborted) return;
  if (failures.length) progress = "";
  else if (!selected.length) progress = "No selected libraries are available to scan.";
  else progress = `Scanned ${countLabel(selected.length, "library", "libraries")}.`;
  if (failures.length) error = `Couldn't scan: ${failures.join(", ")}.`;
}

async function confirm() {
  if (busy || !pending) return;
  busy = true;
  error = "";
  try {
    await persist(pending.ids, pending.scan, true);
  } catch (cause) {
    if (!lifetime.signal.aborted) error = getErrorMessage(cause, "Couldn't save the library selection.");
  } finally {
    if (!lifetime.signal.aborted) busy = false;
  }
}
</script>

<section
  class="@container border-t border-border-subtle"
  aria-label="Connection libraries"
>
  <header class="page-gutter space-y-1 py-3">
    <SectionHeading
      level={3}
      icon={Library}
      class="min-h-7 flex-wrap"
    >
      Libraries
      {#snippet actions()}
        {#if discovering}
          <LoadingState
            inline
            label="Discovering libraries&hellip;"
          />
          <Button
            size="sm"
            variant="ghost"
            disabled={!oncancel}
            onclick={oncancel}
          >
            Cancel
          </Button>
        {:else}
          <SectionSaveActions
            label="selection"
            {dirty}
            {saved}
            busy={busy && !scanning}
            disabled={busy}
            oncancel={() => select(sources, undefined)}
            onsave={() => save(false)}
          />
          {#if sources.length}
            <Button
              size="sm"
              variant="ghost"
              icon={ScanLine}
              loading={busy && scanning}
              disabled={busy || !selectedIds.size}
              onclick={() => save(true)}
            >
              {dirty ? "Save and scan" : "Scan all"}
            </Button>
          {/if}
          {#if !dirty}
            <Button
              size="sm"
              variant="ghost"
              icon={RefreshCw}
              disabled={busy}
              onclick={ondiscover}
            >
              Discover
            </Button>
          {/if}
        {/if}
      {/snippet}
    </SectionHeading>
    <p class="text-meta text-text-muted">{selectedIds.size} selected / {sources.length} discovered</p>
  </header>
  {#if progress}
    <p
      class="page-gutter pb-3 text-label text-text-muted"
      role="status"
    >
      {progress}
    </p>
  {/if}
  {#if error && !confirming}<Notice banner>{error}</Notice>{/if}
  {#if sources.length}
    <CheckboxField
      class="page-gutter border-t border-border-subtle py-2.5 text-text-secondary"
      label="Select all"
      title={allSelected ? "Deselect all libraries" : "Select all libraries"}
      checked={allSelected}
      indeterminate={selectedIds.size > 0 && !allSelected}
      disabled={locked}
      onCheckedChange={(checked) => select(sources, checked)}
    />
    <div class="divide-y divide-border-subtle border-t border-border-subtle">
      {#each sources as source (source.id)}
        <ConnectionSourceRow
          {source}
          {connectionId}
          selected={selectedIds.has(source.id)}
          disabled={locked}
          onselect={(included) => select([source], included)}
        />
      {/each}
    </div>
  {:else if !discovering}
    <EmptyState
      compact
      icon={Library}
      class="border-t border-border-subtle"
      title="No libraries discovered"
      description="Choose Discover to check this account for libraries."
    />
  {/if}
</section>

<AlertDialog.Root bind:open={confirming}>
  <AlertDialog.Confirm
    title="Exclude libraries from synchronization?"
    confirmLabel="Save selection"
    {busy}
    {error}
    onconfirm={confirm}
    onCloseAutoFocus={focus.restore}
  >
    Trakkin will disable the policies listed below and stop their current runs. Your saved catalogs and policy settings
    will stay in Trakkin.
    {#snippet details()}
      {#if pending}<p class="wrap-anywhere text-label text-text-secondary">{pending.impact}</p>{/if}
    {/snippet}
  </AlertDialog.Confirm>
</AlertDialog.Root>
