<script lang="ts">
import { resolve } from "$app/paths";
import ListChecks from "@lucide/svelte/icons/list-checks";
import Lock from "@lucide/svelte/icons/lock";
import Pencil from "@lucide/svelte/icons/pencil";
import Unlock from "@lucide/svelte/icons/unlock";
import { Button, IconButton, Notice, Panel, SectionHeading, Select, Textarea, TextInput } from "@trakkin/svelte";
import { getAbortSignal } from "svelte";
import { getErrorMessage } from "#/lib/api/client.ts";
import * as Api from "#/lib/api/generated/client.ts";
import { pollTask } from "#/lib/api/polling.ts";
import { utf8Hex } from "#/lib/api/scalars.ts";
import { sentenceLabel } from "#/lib/presentation/format.ts";
import { fieldKey, fieldLabel, valueLabel } from "#/lib/presentation/synchronization.ts";
import { sessionRequest } from "#/lib/state/session.ts";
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
let saving = $state(false);
let submitted = $state<string>();
let scope = $state.raw<AbortSignal>();
let revision = $state(0);
const key = $derived(utf8Hex(inspection.key));
const rows = $derived(stateRows(inspection, profile, locks));
const writable = $derived(inspection.state?.tracked && profile && profile.maximumWrites > 0);
const statuses = Object.values(Api.Status).map((value) => ({ value, label: sentenceLabel(value) }));

$effect(() => {
  void revision;
  const signal = AbortSignal.any([getAbortSignal(), sessionRequest().signal]);
  scope = signal;
  profile = undefined;
  locks = [];
  accessError = "";
  void Promise.all([
    Api.profile(sourceId, { signal }),
    Api.itemLocks(sourceId, utf8Hex(inspection.key), { signal }),
  ]).then(
    ([currentProfile, currentLocks]) => {
      if (signal.aborted) return;
      profile = currentProfile;
      locks = currentLocks;
    },
    (cause) => {
      if (!signal.aborted)
        accessError = getErrorMessage(cause, "Could not check which fields you can edit or which are locked.");
    },
  );
});

function edit(row: StateRow) {
  editing = row;
  input = editText(row);
  error = "";
  submitted = undefined;
}

async function save() {
  if (!editing || saving || !scope || !writable) return;
  const signal = scope;
  saving = true;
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
        result.writes.find((write) => write.error)?.error ?? "Trakkin could not confirm that the edit was applied.",
      );
    }
    editing = undefined;
    await onchanged();
  } catch (cause) {
    if (!signal.aborted) error = getErrorMessage(cause, "Could not save the edit.");
  } finally {
    saving = false;
  }
}

async function release(row: StateRow) {
  if (!scope || saving) return;
  const signal = scope;
  saving = true;
  error = "";
  try {
    await Api.removeLock(sourceId, key, row.field, { signal });
    if (!signal.aborted) locks = locks.filter((lock) => fieldKey(lock.value.field) !== row.id);
  } catch (cause) {
    if (!signal.aborted) error = getErrorMessage(cause, "Could not release the lock.");
  } finally {
    saving = false;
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
  {#if submitted}
    <a
      class="text-meta text-accent"
      href={resolve(`synchronization?run=${encodeURIComponent(submitted)}`)}
    >
      View submitted run
    </a>
  {/if}
  {#if error}<p
      role="alert"
      class="mb-3 text-meta text-warning"
    >
      {error}
    </p>{/if}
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
                disabled={saving}
                onclick={() => release(row)}
              />
            {/if}
            {#if writable && (row.capability?.list && member ? row.capability.list.removable : row.capability?.writable)}
              <IconButton
                label={`Edit ${label}`}
                icon={Pencil}
                size="sm"
                disabled={saving}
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
                disabled={saving}
                rows={4}
              />
              {#if row.capability?.clearable}
                <p class="text-meta text-text-muted">Clear the text to remove your note.</p>
              {/if}
            {:else if row.field.kind === "membership"}
              <Select
                ariaLabel={label}
                bind:value={input}
                disabled={saving}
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
                disabled={saving}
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
                disabled={saving}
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
              disabled={saving}
              items={[
                { value: "none", label: "Do not lock" },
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
                loading={saving}
              >
                Save edit
              </Button>
              <Button
                type="button"
                size="sm"
                variant="ghost"
                disabled={saving}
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
