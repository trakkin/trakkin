<script lang="ts">
import List from "@lucide/svelte/icons/list";
import ListChecks from "@lucide/svelte/icons/list-checks";
import LockIcon from "@lucide/svelte/icons/lock";
import Pencil from "@lucide/svelte/icons/pencil";
import Unlock from "@lucide/svelte/icons/unlock";
import { Button, IconButton, Notice, Panel, SectionHeading, Select, Textarea, TextInput } from "@trakkin/svelte";
import { sentenceLabel } from "@trakkin/svelte/format";
import { getAbortSignal, tick } from "svelte";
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
import { focusReturn } from "#/lib/state/focus.ts";
import { editText, editValue, stateRows, type StateRow } from "#/routes/catalog/state.ts";

type Props = { libraryId: string; inspection: Item; onchanged: () => Promise<void> };

type Feedback = {
  id: string;
  tone: "danger" | "warning" | "success";
  message: string;
  run?: string;
};

let { libraryId, inspection, onchanged }: Props = $props();

const focus = focusReturn();
let profile = $state.raw<Profile>();
let locks = $state.raw<Lock[]>([]);
let form = $state<HTMLFormElement>();
let editing = $state.raw<StateRow>();
let input = $state("");
let lock = $state<Protection>("until_sources_change");
let accessError = $state("");
let feedback = $state.raw<Feedback>();
let busy = $state(false);
let scope = $state.raw<AbortSignal>();
let revision = $state(0);
const key = $derived(utf8Hex(inspection.key));
const rows = $derived(stateRows(inspection, profile, locks));
const trackingFields = $derived(rows.filter((row) => row.field.kind !== "membership"));
const lists = $derived(rows.filter((row) => row.field.kind === "membership"));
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

function listMembership({ capability, value }: StateRow) {
  const member = value?.kind === "flag" ? value.value : undefined;
  const status = member === undefined ? "Unknown" : member ? "On list" : "Not on list";
  const actions = [];
  if (member !== true && capability?.writable) actions.push({ value: "true", label: "Add to list" });
  if (member !== false && capability?.list?.removable) actions.push({ value: "false", label: "Remove from list" });
  return { status, actions };
}

async function edit(row: StateRow, value = editText(row)) {
  focus.remember();
  editing = row;
  input = value;
  feedback = undefined;
  await tick();
  form?.querySelector<HTMLElement>('input, textarea, [role="combobox"]')?.focus();
}

async function cancel() {
  editing = undefined;
  feedback = undefined;
  await tick();
  focus.restore();
}

async function save() {
  if (!editing || busy || !scope || !writable) return;
  const signal = scope;
  const row = editing;
  let run: string | undefined;
  busy = true;
  feedback = undefined;
  try {
    const fields = [{ field: row.field, value: editValue(row, input) }];
    const initial = await editItem(libraryId, key, { fields, lock: lock === "none" ? null : lock }, { signal });
    signal.throwIfAborted();
    run = initial.run.id;
    const { result } = await pollTask(
      { id: run, result: initial },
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
      feedback = {
        id: row.id,
        tone: "warning",
        message: "The destination changed. Review your edit in Synchronization.",
        run,
      };
      return;
    }
    if (result.run.status !== "completed" || result.writes.some((write) => write.status !== "applied")) {
      throw new Error(
        result.writes.find((write) => write.error)?.error ?? "Trakkin couldn't confirm that the edit was applied.",
      );
    }
    editing = undefined;
    feedback = { id: row.id, tone: "success", message: "Changes saved.", run };
    await onchanged();
  } catch (cause) {
    if (!signal.aborted)
      feedback = { id: row.id, tone: "danger", message: getErrorMessage(cause, "Couldn't save the edit."), run };
  } finally {
    busy = false;
  }
}

async function release(row: StateRow) {
  if (!scope || busy) return;
  const signal = scope;
  busy = true;
  feedback = undefined;
  try {
    await unlockField(libraryId, key, row.field, { signal });
    if (!signal.aborted) locks = locks.filter((lock) => fieldKey(lock.value.field) !== row.id);
  } catch (cause) {
    if (!signal.aborted)
      feedback = { id: row.id, tone: "danger", message: getErrorMessage(cause, "Couldn't release the lock.") };
  } finally {
    busy = false;
  }
}
</script>

{#snippet unlock(row: StateRow, label: string)}
  {#if row.lock}
    <IconButton
      label={`Release ${label} lock`}
      icon={Unlock}
      size="sm"
      disabled={busy}
      onclick={() => release(row)}
    />
  {/if}
{/snippet}

{#snippet editor(row: StateRow, label: string, submitLabel?: string)}
  {#if row.lock}
    <p class="mt-2 flex items-center gap-2 text-meta text-text-muted">
      <LockIcon
        size={12}
        aria-hidden="true"
      />{sentenceLabel(row.lock.mode)}
    </p>
  {/if}
  {#if feedback?.id === row.id}
    <Notice
      tone={feedback.tone}
      class="mt-3"
    >
      {feedback.message}
      {#snippet actions()}
        {#if feedback?.run}
          <Button
            size="sm"
            href={runHref(feedback.run)}
          >
            View run
          </Button>
        {/if}
      {/snippet}
    </Notice>
  {/if}
  {#if editing?.id === row.id}
    <form
      bind:this={form}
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
      {:else if row.field.kind !== "membership"}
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
        label={submitLabel}
        oncancel={cancel}
      />
    </form>
  {/if}
{/snippet}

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

{#if trackingFields.length || !lists.length}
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
    {#each trackingFields as row (row.id)}
      {const label = $derived(fieldLabel(row.field))}
      <Panel class="p-3">
        <div class="flex items-center justify-between gap-2">
          <div class="min-w-0">
            <div class="text-meta wrap-anywhere text-text-muted">{label}</div>
            <div class="mt-1 text-label whitespace-pre-wrap wrap-anywhere">{valueLabel(row.value, row.counter)}</div>
          </div>
          <div class="flex items-center gap-1">
            {@render unlock(row, label)}
            {#if writable && row.capability?.writable}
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
        {@render editor(row, label)}
      </Panel>
    {:else}
      <p class="py-3 text-label text-text-muted">The provider hasn't reported any tracking data for this item.</p>
    {/each}
  </section>
{/if}

{#if lists.length}
  <section
    aria-label="Lists"
    class="space-y-2"
  >
    <SectionHeading
      level={3}
      icon={List}
    >
      Lists
    </SectionHeading>
    <Panel class="divide-y divide-border-subtle px-3">
      {#each lists as row (row.id)}
        {const label = $derived(row.capability?.list?.label ?? fieldLabel(row.field))}
        {const { status, actions } = $derived(listMembership(row))}
        <div class="py-3">
          <div class="flex flex-wrap items-center gap-2">
            <div class="min-w-0 flex-1 basis-24">
              <div class="text-label font-medium wrap-anywhere">{label}</div>
              <div class="mt-1 text-meta text-text-muted">{status}</div>
            </div>
            <div class="ml-auto flex flex-wrap items-center justify-end gap-1">
              {@render unlock(row, label)}
              {#if writable}
                {#each actions as action (action.value)}
                  <Button
                    size="sm"
                    aria-label={`${action.label} ${label}`}
                    hidden={editing?.id === row.id}
                    disabled={busy}
                    onclick={() => edit(row, action.value)}
                  >
                    {action.label}
                  </Button>
                {/each}
              {/if}
            </div>
          </div>
          {@render editor(row, label, actions.find((action) => action.value === input)?.label)}
        </div>
      {/each}
    </Panel>
  </section>
{/if}
