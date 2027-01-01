<script lang="ts">
import { resolve } from "$app/paths";
import ListChecks from "@lucide/svelte/icons/list-checks";
import Lock from "@lucide/svelte/icons/lock";
import Pencil from "@lucide/svelte/icons/pencil";
import Unlock from "@lucide/svelte/icons/unlock";
import { Button, IconButton, Notice, Panel, SectionHeading, Select, Textarea, TextInput } from "@trakkin/svelte";
import { sentenceLabel } from "@trakkin/svelte/format";
import { getAbortSignal } from "svelte";
import { getErrorMessage } from "#/lib/api/client.ts";
import * as Api from "#/lib/api/generated/client.ts";
import { pollTask } from "#/lib/api/polling.ts";
import { utf8Hex } from "#/lib/api/scalars.ts";
import { fieldKey, fieldLabel, valueLabel } from "#/lib/presentation/synchronization.ts";
import { editText, editValue, stateRows, type StateRow } from "#/routes/catalog/catalog-state.ts";

type Props = { sourceId: string; inspection: Api.Item; onchanged: () => Promise<void> };

let { sourceId, inspection, onchanged }: Props = $props();

let profile = $state.raw<Api.Profile>();
let locks = $state.raw<Api.Lock[]>([]);
let editing = $state.raw<StateRow>();
let input = $state("");
let lock = $state<Api.LockMode | "none">("until_sources_change");
let accessError = $state("");
let error = $state("");
let busy = $state(false);
let submitted = $state<string>();
let scope = $state.raw<AbortSignal>();
let revision = $state(0);
const key = $derived(utf8Hex(inspection.key));
const rows = $derived(stateRows(inspection, profile, locks));
const writable = $derived(inspection.state?.tracked && profile && profile.maximumWrites > 0);
const statuses = Object.values(Api.Status).map((value) => ({ value, label: sentenceLabel(value) }));

$effect(() => {
  void revision;
  void loadAccess(getAbortSignal());
});

async function loadAccess(signal: AbortSignal) {
  scope = signal;
  profile = undefined;
  locks = [];
  accessError = "";
  try {
    const loaded = await Promise.all([Api.profile(sourceId, { signal }), Api.itemLocks(sourceId, key, { signal })]);
    if (!signal.aborted) [profile, locks] = loaded;
  } catch (cause) {
    if (!signal.aborted)
      accessError = getErrorMessage(cause, "Couldn't check which fields you can edit or which are locked.");
  }
}

function edit(row: StateRow) {
  editing = row;
  input = editText(row);
  error = "";
  submitted = undefined;
}

async function save() {
  if (!editing || busy || !scope || !writable) return;
  const signal = scope;
  busy = true;
  error = "";
  try {
    const fields = [{ field: editing.field, value: editValue(editing, input) }];
    const initial = await Api.editItem(sourceId, key, { fields, lock: lock === "none" ? null : lock }, { signal });
    signal.throwIfAborted();
    submitted = initial.run.id;
    const { result } = await pollTask(
      { id: submitted, result: initial },
      async (id, signal) => ({ id, result: await Api.run(id, { signal }) }),
      {
        signal,
        interval: 500,
        finished: ({ result }) => !["queued", "planning", "applying"].includes(result.run.status),
      },
    );
    signal.throwIfAborted();
    if (result.run.status === "awaiting_review") {
      editing = undefined;
      error = "The destination changed. Review your edit in Synchronization.";
      return;
    }
    if (result.run.status !== "completed" || result.writes.some((write) => write.status !== "applied")) {
      throw new Error(
        result.writes.find((write) => write.error)?.error ?? "Trakkin couldn't confirm that the edit was applied.",
      );
    }
    editing = undefined;
    await onchanged();
  } catch (cause) {
    if (!signal.aborted) error = getErrorMessage(cause, "Couldn't save the edit.");
  } finally {
    busy = false;
  }
}

async function release(row: StateRow) {
  if (!scope || busy) return;
  const signal = scope;
  busy = true;
  error = "";
  try {
    await Api.removeLock(sourceId, key, row.field, { signal });
    if (!signal.aborted) locks = locks.filter((lock) => fieldKey(lock.value.field) !== row.id);
  } catch (cause) {
    if (!signal.aborted) error = getErrorMessage(cause, "Couldn't release the lock.");
  } finally {
    busy = false;
  }
}
</script>

<section aria-label="Current state">
  <SectionHeading
    class="mb-3"
    level={3}
    icon={ListChecks}
  >
    Current state
  </SectionHeading>
  {#if accessError}
    <Notice
      tone="warning"
      class="mb-3"
    >
      Editing is unavailable. {accessError}
      {#snippet actions()}<Button
          size="sm"
          variant="ghost"
          onclick={() => revision++}
        >
          Retry
        </Button>{/snippet}
    </Notice>
  {/if}
  {#if error}
    <Notice
      tone="warning"
      class="mb-3"
    >
      {error}
    </Notice>
  {/if}
  {#if submitted}
    <Button
      size="sm"
      class="mb-3"
      href={resolve(`synchronization?run=${encodeURIComponent(submitted)}`)}
    >
      View submitted run
    </Button>
  {/if}
  <div class="space-y-2">
    {#each rows as row (row.id)}
      {const label = $derived(row.capability?.list?.label ?? fieldLabel(row.field))}
      {const member = $derived(row.value?.kind === "flag" && row.value.value)}
      <Panel class="p-3">
        <div class="flex items-center justify-between gap-2">
          <div>
            <div class="text-meta text-text-muted">{label}</div>
            <div class="mt-1 text-label whitespace-pre-wrap wrap-anywhere">{valueLabel(row.value, row.counter)}</div>
          </div>
          <div class="flex items-center gap-1">
            {#if row.lock}
              <IconButton
                label={`Release ${label} lock`}
                icon={Unlock}
                size="sm"
                disabled={busy}
                onclick={() => release(row)}
              />
            {/if}
            {#if writable && (row.capability?.list && member ? row.capability.list.removable : row.capability?.writable)}
              <IconButton
                label={`Edit ${label}`}
                icon={Pencil}
                size="sm"
                disabled={busy}
                onclick={() => edit(row)}
              />
            {/if}
          </div>
        </div>
        {#if row.lock}
          <p class="mt-2 flex items-center gap-2 text-meta text-text-muted">
            <Lock size={12} />{sentenceLabel(row.lock.mode)}
          </p>
        {/if}
        {#if editing?.id === row.id}
          <form
            class="mt-3 grid gap-2"
            onsubmit={(event) => {
              event.preventDefault();
              void save();
            }}
          >
            {#if row.field.kind === "note"}
              <Textarea
                aria-label={label}
                bind:value={input}
                disabled={busy}
                rows={4}
              />
              {#if row.capability?.clearable}
                <p class="text-meta text-text-muted">Clear the text to remove your note.</p>
              {/if}
            {:else if row.field.kind === "membership"}
              <Select
                ariaLabel={label}
                bind:value={input}
                disabled={busy}
                items={[
                  ...(row.capability?.writable ? [{ value: "true", label: "On list" }] : []),
                  ...(row.capability?.list?.removable ? [{ value: "false", label: "Remove from list" }] : []),
                ]}
              />
            {:else if row.field.kind === "completed" || row.field.kind === "status"}
              <Select
                ariaLabel={label}
                allowDeselect={row.capability?.clearable}
                bind:value={input}
                disabled={busy}
                items={row.field.kind === "completed"
                  ? [
                      { value: "true", label: "Yes" },
                      { value: "false", label: "No" },
                    ]
                  : statuses}
              />
            {:else}
              <TextInput
                aria-label={label}
                bind:value={input}
                disabled={busy}
              />
            {/if}
            {#if row.counter}
              <p class="text-meta text-text-muted">
                Enter a decimal or fraction in {row.counter.axis} units. One unit is {row.counter.ticksPerUnit} ticks.
              </p>
            {/if}
            <Select
              ariaLabel="Lock edit"
              value={lock}
              disabled={busy}
              items={[
                { value: "none", label: "Don't lock" },
                { value: "permanent", label: "Lock permanently" },
                { value: "until_sources_change", label: "Lock until sources change" },
              ]}
              onValueChange={(value) => {
                lock = value as Api.LockMode | "none";
              }}
            />
            <div class="flex gap-2">
              <Button
                type="submit"
                size="sm"
                loading={busy}
              >
                Save edit
              </Button>
              <Button
                size="sm"
                variant="ghost"
                disabled={busy}
                onclick={() => (editing = undefined)}
              >
                Cancel
              </Button>
            </div>
          </form>
        {/if}
      </Panel>
    {:else}
      <p class="py-3 text-label text-text-muted">The provider hasn't reported any tracking data for this item.</p>
    {/each}
  </div>
</section>
