<script lang="ts">
import History from "@lucide/svelte/icons/history";
import { Button, Checkbox, Chip, Dialog, LoadingState, Notice, Tabs, TextInput } from "@trakkin/svelte";
import { getAbortSignal } from "svelte";
import { SvelteMap } from "svelte/reactivity";
import { getErrorMessage } from "#/lib/api/client.ts";
import * as Api from "#/lib/api/generated/client.ts";
import { PagedResults } from "#/lib/api/paged-results.svelte.ts";
import { utf8Hex } from "#/lib/api/scalars.ts";
import RecoveryAction from "#/lib/components/RecoveryAction.svelte";
import { formatInstant } from "#/lib/presentation/format.ts";
import { fieldKey, fieldLabel, valueLabel } from "#/lib/presentation/synchronization.ts";
import { sessionRequest } from "#/lib/state/session.ts";

let { sourceId, itemKey, available = true }: { sourceId: string; itemKey?: string; available?: boolean } = $props();
const checkpoints = new PagedResults<Api.Checkpoint, string>("Could not load library checkpoints.");
const versions = new PagedResults<Api.ItemVersion, string>("Could not load item history.");
let open = $state(false);
let tab = $state("checkpoints");
let search = $state("");
let removedKey = $state<string>();
let locked = $state<boolean>();
let unlocking = $state(false);
let lockError = $state("");
let lockScope = $state.raw<AbortSignal>();
let selected = $state<Api.ItemVersion>();
let checkpoint = $state<Api.Checkpoint>();
const fields = new SvelteMap<string, Api.Field>();
const key = $derived(itemKey ?? removedKey);
const showingCheckpoints = $derived(!key && tab === "checkpoints");
const page = $derived(showingCheckpoints ? checkpoints : versions);

$effect(() => {
  if (!open) return;
  const source = sourceId;
  const current = key;
  const query = search;
  selected = undefined;
  checkpoint = undefined;
  if (showingCheckpoints) {
    checkpoints.start(async (cursor, signal) => {
      const items = await Api.checkpoints(source, { cursor }, { signal });
      return { items, nextCursor: items.length === 25 ? items.at(-1)?.id : undefined };
    });
  } else {
    versions.start(async (cursor, signal) => {
      const items = await Api.versions(
        source,
        current ? { key: current, before: cursor ? Number(cursor) : undefined } : { after: cursor, search: query },
        { signal },
      );
      const last = items.at(-1);
      return {
        items,
        nextCursor: items.length === 25 && last ? (current ? String(last.revision) : last.item.key) : undefined,
      };
    });
  }
});

$effect(() => {
  locked = false;
  lockError = "";
  if (!open || !removedKey || !available) return;
  locked = undefined;
  const signal = AbortSignal.any([getAbortSignal(), sessionRequest().signal]);
  lockScope = signal;
  void Api.itemLocks(sourceId, utf8Hex(removedKey), { signal }).then(
    (locks) => {
      if (!signal.aborted) locked = locks.some((lock) => lock.value.field.kind === "tracking");
    },
    (cause) => {
      if (!signal.aborted) lockError = getErrorMessage(cause, "Could not check the entry lock.");
    },
  );
});

async function release() {
  if (!removedKey || !lockScope || unlocking) return;
  const signal = lockScope;
  unlocking = true;
  lockError = "";
  try {
    await Api.removeLock(sourceId, utf8Hex(removedKey), { kind: "tracking" }, { signal });
    if (!signal.aborted) locked = false;
  } catch (cause) {
    if (!signal.aborted) lockError = getErrorMessage(cause, "Could not release the entry lock.");
  } finally {
    unlocking = false;
  }
}

function choose(version: Api.ItemVersion) {
  selected = version;
  fields.clear();
  for (const { field } of version.item.state?.fields ?? []) fields.set(fieldKey(field), field);
}

function close() {
  open = false;
  removedKey = undefined;
  search = "";
  tab = "checkpoints";
}
</script>

<Button
  size="sm"
  variant="secondary"
  icon={History}
  onclick={() => (open = true)}
  aria-label={itemKey ? "Version history" : "Recovery"}
>
  <span class={itemKey ? undefined : "hidden sm:inline"}>{itemKey ? "Version history" : "Recovery"}</span>
</Button>
<Dialog.Root
  {open}
  onOpenChange={(v) => {
    if (!v) close();
  }}
>
  <Dialog.Drawer>
    <Dialog.Header
      title={key ? "Version history" : "Library recovery"}
      closeLabel="Close recovery"
      onclose={close}
    />
    <div class="min-h-0 flex-1 space-y-4 overflow-y-auto overscroll-contain p-(--dialog-padding)">
      {#if !key}
        <Tabs.Root
          value={tab}
          onValueChange={(value) => (tab = value)}
        >
          <Tabs.List aria-label="Recovery history">
            <Tabs.Trigger value="checkpoints">Checkpoints</Tabs.Trigger>
            <Tabs.Trigger value="removed">{available ? "Removed entries" : "Saved entries"}</Tabs.Trigger>
          </Tabs.List>
        </Tabs.Root>
      {:else if removedKey}
        <Button
          size="sm"
          variant="ghost"
          onclick={() => (removedKey = undefined)}
        >
          Back to {available ? "removed" : "saved"} entries
        </Button>
        {#if locked}
          <p class="text-meta text-text-secondary">
            This entry is locked against recreation. Unlocking it allows synchronization to add it again.
          </p>
          <Button
            size="sm"
            variant="secondary"
            loading={unlocking}
            onclick={() => void release()}
          >
            Unlock entry
          </Button>
        {/if}
        {#if lockError}<Notice tone="warning">{lockError}</Notice>{/if}
      {/if}
      {#if !available}<Notice tone="warning">
          Saved values are available offline. Reconnect or select this library to restore them.
        </Notice>{/if}
      {#if showingCheckpoints}
        <p class="text-meta text-text-muted">
          A checkpoint records what Trakkin last observed. A complete scan is required before a library restore.
        </p>
        {#each checkpoints.items as point (point.id)}
          <div class="space-y-2 border-b border-border-subtle pb-3">
            <button
              class="w-full space-y-1 text-left disabled:opacity-60 enabled:cursor-pointer enabled:hover:text-accent"
              disabled={!point.complete}
              onclick={() => (checkpoint = point)}
            >
              <span class="block text-label font-medium">
                {formatInstant(point.capturedAt)} &middot; {point.runId
                  ? "Before changes"
                  : point.scanId
                    ? "Scan complete"
                    : "Before provider change"}
              </span>
              <span class="block text-meta text-text-secondary">
                {point.complete ? "Complete" : "Partial \u00b7 item history only"} &middot; Revision {point.revision}{point.providerVersion
                  ? " \u00b7 v" + point.providerVersion
                  : ""}
              </span>
            </button>
            {#if checkpoint?.id === point.id}
              <RecoveryAction
                disabled={!available}
                target={{ kind: "library", source: sourceId, checkpoint: point.id }}
              />
            {/if}
          </div>
        {/each}
      {:else}
        {#if !key}<TextInput
            aria-label={available ? "Search removed entries" : "Search saved entries"}
            placeholder="Search saved titles"
            bind:value={search}
          />{/if}
        {#each versions.items as version (JSON.stringify([version.item.key, version.revision]))}
          {const item = $derived(version.item)}
          <div class="space-y-3 border-b border-border-subtle pb-3">
            {#if !key}
              <Button
                variant="ghost"
                onclick={() => (removedKey = item.key)}
              >
                {item.title || item.key}
              </Button>
              <p class="text-meta text-text-secondary">
                Last tracked version &middot; {formatInstant(version.observedAt)}
              </p>
            {:else}
              <button
                class="block w-full cursor-pointer space-y-1 text-left hover:text-accent"
                onclick={() => choose(version)}
              >
                <span class="block text-label font-medium">
                  {item.title || item.key} &middot; {formatInstant(version.observedAt)}
                </span>
                <span class="block text-meta text-text-secondary">
                  Revision {version.revision} &middot; {version.writeId
                    ? "Confirmed change"
                    : version.scanId
                      ? "Scan"
                      : "Observation"}{version.providerVersion ? " \u00b7 v" + version.providerVersion : ""}
                </span>
                {#if version.retired}<Chip size="inline">Unavailable</Chip>
                {:else if !item.state?.tracked}<Chip size="inline">{item.state ? "Untracked" : "No user state"}</Chip>
                {:else if !version.validUntil}<Chip size="inline">Current</Chip>{/if}
              </button>
              {#if selected?.revision === version.revision && item.state?.tracked && !version.retired}
                {#each item.state.fields as field (fieldKey(field.field))}
                  {const id = $derived(fieldKey(field.field))}
                  {const counter = $derived(
                    item.addresses.find(
                      (a) => a.kind === "counter" && field.field.kind === "progress" && a.field === field.field.axis,
                    ),
                  )}
                  <label class="flex items-start gap-2 text-label">
                    <Checkbox
                      checked={fields.has(id)}
                      onCheckedChange={(checked) => {
                        if (checked) fields.set(id, field.field);
                        else fields.delete(id);
                      }}
                    />
                    <span class="min-w-0 flex-1 wrap-anywhere">
                      {fieldLabel(field.field)} &middot; {valueLabel(
                        field.value,
                        counter?.kind === "counter" ? counter : undefined,
                      )}
                      {#if field.field.kind === "rating" && item.ratingScale}
                        ({item.ratingScale.minimum}&ndash;{item.ratingScale.maximum}){/if}
                    </span>
                  </label>
                {/each}
                <RecoveryAction
                  disabled={!available || locked !== false || !fields.size}
                  target={{
                    kind: "item",
                    source: sourceId,
                    key: item.key,
                    revision: version.revision,
                    fields: [...fields.values()],
                  }}
                />
              {/if}
            {/if}
          </div>
        {/each}
      {/if}
      {#if page.loading}<LoadingState
          inline
          label="Loading history&hellip;"
        />
      {:else if page.error}<Notice tone="warning">
          {page.error}
          {#snippet actions()}<Button
              size="sm"
              onclick={() => void page.load()}
            >
              Retry
            </Button>{/snippet}
        </Notice>
      {:else if !page.items.length}<p class="text-label text-text-muted">No saved history found.</p>
      {:else if page.cursor}<Button
          size="sm"
          variant="secondary"
          onclick={() => void page.load()}
        >
          Load more
        </Button>
      {:else if showingCheckpoints}<p class="text-meta text-text-muted">
          Oldest retained checkpoint &middot; {formatInstant(checkpoints.items.at(-1)!.capturedAt)}
        </p>
      {/if}
    </div>
  </Dialog.Drawer>
</Dialog.Root>
