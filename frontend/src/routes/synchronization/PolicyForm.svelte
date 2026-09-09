<script lang="ts">
import { getErrorMessage } from "$/lib/api/client";
import { createPolicy, updatePolicy, type PolicyRequest, type PolicyResponse } from "$/lib/api/generated/client";
import LibrarySelect, { type Option } from "$/routes/synchronization/LibrarySelect.svelte";
import { Button, Dialog, Field, Notice, Switch, TextInput } from "@trakkin/svelte";
import { untrack } from "svelte";

type Props = {
  open: boolean;
  options: Option[];
  policy?: PolicyResponse;
  onsaved: () => void;
};

let { open = $bindable(), options, policy, onsaved }: Props = $props();

let form = $state<PolicyRequest>(empty());
let scheduled = $state(false);
let minutes = $state(60);
let busy = $state(false);
let error = $state("");

$effect(() => {
  if (open) untrack(reset);
});

function empty(): PolicyRequest {
  return { displayName: "", source: "", destination: "", requiresReview: true };
}

function reset() {
  form = policy
    ? {
        displayName: policy.displayName,
        source: policy.source.id,
        destination: policy.destination.id,
        requiresReview: policy.requiresReview,
      }
    : empty();
  scheduled = !!policy?.intervalMinutes;
  minutes = policy?.intervalMinutes ?? 60;
  error = "";
}

async function submit(event: SubmitEvent) {
  event.preventDefault();
  busy = true;
  error = "";
  const request = { ...form, intervalMinutes: scheduled ? minutes : null };
  try {
    await (policy ? updatePolicy(policy.id, request) : createPolicy(request));
    onsaved();
  } catch (cause) {
    error = getErrorMessage(cause, "The policy could not be saved");
  } finally {
    busy = false;
  }
}
</script>

<Dialog.Root bind:open>
  <Dialog.Drawer size="md">
    <Dialog.Header
      title={policy ? `Edit ${policy.displayName}` : "Create a policy"}
      closeLabel="Close"
      disabled={busy}
      onclose={() => (open = false)}
    />
    <form
      class="flex min-h-0 flex-1 flex-col"
      onsubmit={submit}
    >
      <Dialog.Body class="grid content-start gap-3">
        <Field label="Name">
          <TextInput
            required
            autocomplete="off"
            bind:value={form.displayName}
          />
        </Field>
        <LibrarySelect
          label="From"
          {options}
          bind:value={form.source}
        />
        <LibrarySelect
          label="To"
          {options}
          bind:value={form.destination}
        />
        <label class="flex items-center justify-between gap-3">
          Review changes before they are written
          <Switch bind:checked={form.requiresReview} />
        </label>
        <label class="flex items-center justify-between gap-3">
          Run on a schedule
          <Switch bind:checked={scheduled} />
        </label>
        {#if scheduled}
          <Field label="Minutes between runs">
            <TextInput
              required
              type="number"
              min="1"
              bind:value={minutes}
            />
          </Field>
        {/if}
        {#if error}<Notice>{error}</Notice>{/if}
      </Dialog.Body>
      <Dialog.Footer>
        <Button
          type="submit"
          variant="primary"
          loading={busy}
          disabled={!form.source || !form.destination || form.source === form.destination}>Save</Button
        >
      </Dialog.Footer>
    </form>
  </Dialog.Drawer>
</Dialog.Root>
