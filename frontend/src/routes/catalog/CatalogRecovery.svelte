<script lang="ts">
import * as Api from "$/lib/api/generated/client";
import { PagedResults } from "$/lib/api/paged-results.svelte";
import RecoveryAction from "$/lib/components/RecoveryAction.svelte";
import { formatInstant } from "$/lib/presentation/format";
import { fieldKey, fieldLabel, valueLabel } from "$/lib/presentation/synchronization";
import { History } from "@lucide/svelte";
import { Button, Checkbox, Chip, Dialog, LoadingState, Notice } from "@trakkin/svelte";
import { SvelteMap } from "svelte/reactivity";

let { sourceId, itemKey }: { sourceId: string; itemKey: string } = $props();
const versions = new PagedResults<Api.ItemVersion, string>("Could not load item history.");
let open = $state(false);
let selected = $state<Api.ItemVersion>();
const fields = new SvelteMap<string, Api.Field>();

$effect(() => {
  if (!open) return;
  const source = sourceId;
  const key = itemKey;
  selected = undefined;
  versions.start(async (cursor, signal) => {
    const items = await Api.versions(source, { key, before: cursor ? Number(cursor) : undefined }, { signal });
    const last = items.at(-1);
    return { items, nextCursor: items.length === 25 && last ? String(last.revision) : undefined };
  });
});

function choose(version: Api.ItemVersion) {
  selected = version;
  fields.clear();
  for (const { field } of version.item.state?.fields ?? []) fields.set(fieldKey(field), field);
}

function close() {
  open = false;
}
</script>

<Button
  size="sm"
  variant="secondary"
  icon={History}
  onclick={() => (open = true)}>Version history</Button
>
<Dialog.Root
  {open}
  onOpenChange={(v) => {
    if (!v) close();
  }}
>
  <Dialog.Drawer>
    <Dialog.Header
      title="Version history"
      closeLabel="Close recovery"
      onclose={close}
    />
    <div class="min-h-0 flex-1 space-y-4 overflow-y-auto overscroll-contain p-(--dialog-padding)">
      {#each versions.items as version (version.revision)}
        {@const item = version.item}
        <div class="space-y-3 border-b border-border-subtle pb-3">
          <button
            class="block w-full cursor-pointer space-y-1 text-left hover:text-accent"
            onclick={() => choose(version)}
          >
            <span class="block text-label font-medium"
              >{item.title || item.key} &middot; {formatInstant(version.observedAt)}</span
            >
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
              {@const id = fieldKey(field.field)}
              {@const counter = item.addresses.find(
                (a) => a.kind === "counter" && field.field.kind === "progress" && a.field === field.field.axis,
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
              disabled={!fields.size}
              target={{
                kind: "item",
                source: sourceId,
                key: item.key,
                revision: version.revision,
                fields: [...fields.values()],
              }}
            />
          {/if}
        </div>
      {/each}
      {#if versions.loading}<LoadingState
          inline
          label="Loading history&hellip;"
        />
      {:else if versions.error}<Notice tone="warning"
          >{versions.error}
          {#snippet actions()}<Button
              size="sm"
              onclick={() => void versions.load()}>Retry</Button
            >{/snippet}
        </Notice>
      {:else if !versions.items.length}<p class="text-label text-text-muted">No saved history found.</p>
      {:else if versions.cursor}<Button
          size="sm"
          variant="secondary"
          onclick={() => void versions.load()}>Load more</Button
        >
      {/if}
    </div>
  </Dialog.Drawer>
</Dialog.Root>
