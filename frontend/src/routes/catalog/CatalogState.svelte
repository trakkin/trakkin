<script lang="ts">
import ListChecks from "@lucide/svelte/icons/list-checks";
import LockIcon from "@lucide/svelte/icons/lock";
import Pencil from "@lucide/svelte/icons/pencil";
import Unlock from "@lucide/svelte/icons/unlock";
import { Button, IconButton, Notice, Panel, SectionHeading, Select, Textarea, TextInput } from "@trakkin/svelte";
import { sentenceLabel } from "@trakkin/svelte/format";
import { getAbortSignal } from "svelte";
import { getErrorMessage } from "#/lib/api/client.ts";
import {
  editItem,
  getProfile,
  getRun,
  listItemLocks,
  Status,
  unlockField,
  type Item,
  type Lock,
  type Profile,
  type Protection,
} from "#/lib/api/generated/client.ts";
import { pollTask } from "#/lib/api/polling.ts";
import { utf8Hex } from "#/lib/api/scalars.ts";
import SaveActions from "#/lib/components/SaveActions.svelte";
import { runHref } from "#/lib/presentation/links.ts";
import { fieldKey, fieldLabel, valueLabel, lockOptions, isActive } from "#/lib/presentation/synchronization.ts";
import { editText, editValue, stateRows, type StateRow } from "#/routes/catalog/state.ts";

type Props = { libraryId: string; inspection: Item; onchanged: () => Promise<void> };

let { libraryId, inspection, onchanged }: Props = $props();

let profile = $state.raw<Profile>();
let locks = $state.raw<Lock[]>([]);
let editing = $state.raw<StateRow>();
let input = $state("");
let lock = $state<Protection>("until_sources_change");
let accessError = $state("");
let error = $state("");
let busy = $state(false);
let submitted = $state<string>();
let outcome = $state<"review" | "saved">();
let scope = $state.raw<AbortSignal>();
let revision = $state(0);
const key = $derived(utf8Hex(inspection.key));
const rows = $derived(stateRows(inspection, profile, locks));
const writable = $derived(inspection.state?.tracked && profile && profile.maximumWrites > 0);
const statuses = Object.values(Status).map((value) => ({ value, label: sentenceLabel(value) }));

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
    const loaded = await Promise.all([getProfile(libraryId, { signal }), listItemLocks(libraryId, key, { signal })]);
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
  outcome = undefined;
}

async function save() {
  if (!editing || busy || !scope || !writable) return;
  const signal = scope;
  busy = true;
  error = "";
  try {
    const fields = [{ field: editing.field, value: editValue(editing, input) }];
    const initial = await editItem(libraryId, key, { fields, lock: lock === "none" ? null : lock }, { signal });
    signal.throwIfAborted();
    submitted = initial.run.id;
    const { result } = await pollTask(
      { id: submitted, result: initial },
      async (id, signal) => ({ id, result: await getRun(id, { signal }) }),
      {
        signal,
        interval: 500,
        finished: ({ result }) => !isActive(result.run.status),
      },
    );
    signal.throwIfAborted();
    if (result.run.status === "awaiting_review") {
      editing = undefined;
      outcome = "review";
      return;
    }
    if (result.run.status !== "completed" || result.writes.some((write) => write.status !== "applied")) {
      throw new Error(
        result.writes.find((write) => write.error)?.error ?? "Trakkin couldn't confirm that the edit was applied.",
      );
    }
    editing = undefined;
    outcome = "saved";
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
    await unlockField(libraryId, key, row.field, { signal });
    if (!signal.aborted) locks = locks.filter((lock) => fieldKey(lock.value.field) !== row.id);
  } catch (cause) {
    if (!signal.aborted) error = getErrorMessage(cause, "Couldn't release the lock.");
  } finally {
    busy = false;
  }
}
</script>

{#snippet viewRun()}
  {#if submitted}
    <Button
      size="sm"
      href={runHref(submitted)}
    >
      View run
    </Button>
  {/if}
{/snippet}

<section
  aria-label="Current state"
  class="space-y-2"
>
  <SectionHeading
    level={3}
    icon={ListChecks}
  >
    Current state
  </SectionHeading>
  {#if accessError}
    <Notice>
      Editing is unavailable. {accessError}
      {#snippet actions()}
        <Button
          size="sm"
          onclick={() => revision++}
        >
          Retry
        </Button>
      {/snippet}
    </Notice>
  {/if}
  {#if error}<Notice actions={viewRun}>{error}</Notice>
  {:else if outcome === "review"}
    <Notice
      tone="warning"
      actions={viewRun}
    >
      The destination changed. Review your edit in Synchronization.
    </Notice>
  {:else if outcome === "saved"}
    <Notice
      tone="success"
      actions={viewRun}
    >
      Changes saved.
    </Notice>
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
            <LockIcon
              size={12}
              aria-hidden="true"
            />{sentenceLabel(row.lock.mode)}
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
              items={lockOptions}
              onValueChange={(value) => {
                lock = value as Protection;
              }}
            />
            <SaveActions
              {busy}
              oncancel={() => (editing = undefined)}
            />
          </form>
        {/if}
      </Panel>
    {:else}
      <p class="py-3 text-label text-text-muted">The provider hasn't reported any tracking data for this item.</p>
    {/each}
  </div>
</section>
