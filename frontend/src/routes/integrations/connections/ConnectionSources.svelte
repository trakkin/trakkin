<script lang="ts">
import Library from "@lucide/svelte/icons/library";
import RefreshCw from "@lucide/svelte/icons/refresh-cw";
import Save from "@lucide/svelte/icons/save";
import { AlertDialog, Button, Checkbox, EmptyState, LoadingState, Notice } from "@trakkin/svelte";
import { countLabel } from "@trakkin/svelte/format";
import { onDestroy } from "svelte";
import { waitForScan, requireCompletedScan } from "#/lib/api/catalog.ts";
import { ApiRequestError, getErrorMessage } from "#/lib/api/client.ts";
import type { ConnectionSource } from "#/lib/api/connections.ts";
import { latestScan, selectConnectionSources } from "#/lib/api/generated/client.ts";
import { latestRequest } from "#/lib/api/latest-request.ts";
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

let edits = $state<Map<string, boolean>>(new Map());
const selectedIds = $derived(
  new Set(sources.filter((source) => edits.get(source.id) ?? source.included).map((source) => source.id)),
);
let busy = $state(false);
let error = $state("");
let notice = $state("");
let confirmationOpen = $state(false);
let pending = $state<{ ids: string[]; scan: boolean; impact: string }>();
let selectionTrigger: HTMLButtonElement | undefined;
const controller = new AbortController();
const scans = latestRequest();
let dirty = $derived(sources.some((source) => source.included !== selectedIds.has(source.id)));
let allSelected = $derived(sources.length > 0 && selectedIds.size === sources.length);
let locked = $derived(busy || discovering);

onDestroy(() => controller.abort());

function select(group: ConnectionSource[], included: boolean) {
  const next = new Map(edits);
  for (const source of group) {
    if (source.included === included) next.delete(source.id);
    else next.set(source.id, included);
  }
  scans.cancel();
  edits = next;
  error = "";
  notice = "";
}

async function save(scan: boolean, trigger: HTMLButtonElement) {
  if (locked) return;
  selectionTrigger = trigger;
  busy = true;
  error = "";
  notice = "";
  const ids = [...selectedIds];
  try {
    await persist(ids, scan, false);
  } catch (cause) {
    if (controller.signal.aborted) return;
    if (cause instanceof ApiRequestError && cause.code === "source_selection_confirmation_required") {
      pending = { ids, scan, impact: cause.message };
      confirmationOpen = true;
    } else {
      error = getErrorMessage(cause, "Source selection could not be saved");
    }
  } finally {
    if (!controller.signal.aborted) busy = false;
  }
}

async function persist(ids: string[], scan: boolean, confirmed: boolean) {
  scans.cancel();
  const saved = await selectConnectionSources(
    connectionId,
    { sourceIds: ids, confirmSynchronizationImpact: confirmed, scan },
    { signal: controller.signal },
  );
  if (controller.signal.aborted) return;
  confirmationOpen = false;
  edits = new Map();
  onsaved(saved);
  if (!scan) {
    notice = "Library selection saved.";
    return;
  }
  const selected = saved.filter((source) => source.included && source.availability === "available");
  void followScans(selected, scans.start(controller.signal));
}

async function followScans(selected: ConnectionSource[], signal: AbortSignal) {
  const failures: string[] = [];
  for (const [index, source] of selected.entries()) {
    if (signal.aborted) return;
    notice = `Selection saved. Scanning in the background (${index} of ${selected.length} finished).`;
    try {
      const queued = await latestScan(source.id, { signal });
      if (!queued) throw new Error("Could not find the queued scan.");
      const result = await waitForScan(queued, signal);
      requireCompletedScan(result);
    } catch (cause) {
      if (signal.aborted) return;
      failures.push(`${source.displayName}: ${getErrorMessage(cause, "Scan did not complete")}`);
    }
  }
  if (signal.aborted) return;
  notice = failures.length
    ? "Library selection saved."
    : selected.length
      ? `Selection saved. Scanned ${countLabel(selected.length, "library", "libraries")}.`
      : "Selection saved. No selected libraries are available to scan.";
  if (failures.length) error = `Could not scan: ${failures.join(", ")}.`;
}

async function confirm() {
  if (busy || !pending) return;
  busy = true;
  error = "";
  try {
    await persist(pending.ids, pending.scan, true);
  } catch (cause) {
    if (!controller.signal.aborted) error = getErrorMessage(cause, "Source selection could not be saved");
  } finally {
    if (!controller.signal.aborted) busy = false;
  }
}
</script>

<section
  class="@container border-t border-border-subtle"
  aria-label="Connection sources"
>
  <header class="page-gutter flex flex-wrap items-center justify-between gap-2 py-3">
    <div>
      <h3 class="text-label font-medium text-text-primary">Libraries</h3>
      <p class="mt-0.5 text-meta text-text-muted">{selectedIds.size} selected / {sources.length} discovered</p>
    </div>
    <div class="flex items-center gap-2">
      {#if discovering}
        <LoadingState
          inline
          label="Discovering sources"
        />
        <Button
          disabled={!oncancel}
          onclick={oncancel}
          size="sm"
          variant="ghost"
        >
          Cancel
        </Button>
      {:else}
        <Button
          disabled={busy}
          onclick={ondiscover}
          size="sm"
          variant="ghost"
          icon={RefreshCw}
        >
          Discover
        </Button>
      {/if}
    </div>
  </header>
  {#if sources.length === 0}
    {#if !discovering}
      <EmptyState
        compact
        icon={Library}
        class="border-t border-border-subtle"
        title="No sources discovered"
        description="Choose Discover to check this account for libraries."
      />
    {/if}
  {:else}
    <label
      class="page-gutter flex cursor-pointer items-center gap-2.5 border-t border-border-subtle py-2.5 text-label text-text-secondary"
    >
      <Checkbox
        title={allSelected ? "Deselect all sources" : "Select all sources"}
        checked={allSelected}
        indeterminate={selectedIds.size > 0 && !allSelected}
        disabled={locked}
        onCheckedChange={(checked) => select(sources, checked)}
      />
      Select all
    </label>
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
    <footer class="page-gutter control-group flex-wrap justify-end border-t border-border-subtle py-3">
      {#if dirty}<span class="mr-auto text-meta text-text-muted">Unsaved changes</span>{/if}
      <Button
        disabled={locked || !dirty}
        onclick={(event: MouseEvent & { currentTarget: HTMLButtonElement }) => save(false, event.currentTarget)}
        size="sm"
        variant="ghost"
        icon={Save}
      >
        Save
      </Button>
      <Button
        loading={busy}
        icon={RefreshCw}
        disabled={locked || selectedIds.size === 0}
        onclick={(event: MouseEvent & { currentTarget: HTMLButtonElement }) => save(true, event.currentTarget)}
        size="sm"
      >
        Save and scan
      </Button>
    </footer>
  {/if}
  {#if notice}<p
      class="page-gutter pb-3 text-label text-text-muted"
      role="status"
    >
      {notice}
    </p>{/if}
  {#if error && !confirmationOpen}<Notice banner>{error}</Notice>{/if}
</section>

<AlertDialog.Root bind:open={confirmationOpen}>
  <AlertDialog.Confirm
    title="Exclude sources from synchronization?"
    confirmLabel="Save selection"
    {busy}
    {error}
    onconfirm={confirm}
    onCloseAutoFocus={(event) => {
      event.preventDefault();
      selectionTrigger?.focus();
    }}
  >
    Trakkin will disable the policies listed below and stop their current runs. Your saved catalogs and policy settings
    will stay in Trakkin.
    {#snippet details()}
      {#if pending}<p class="wrap-anywhere text-label text-text-secondary">{pending.impact}</p>{/if}
    {/snippet}
  </AlertDialog.Confirm>
</AlertDialog.Root>
