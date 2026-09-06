<script lang="ts">
import { getErrorMessage } from "$/lib/api/client";
import { addMappingSource } from "$/lib/api/generated/client";
import { Button, Dialog, Field, Notice, TextInput } from "@trakkin/svelte";

type Props = {
  open: boolean;
  onadded: () => void;
};

let { open = $bindable(), onadded }: Props = $props();

let repository = $state("");
let branch = $state("main");
let displayName = $state("");
let busy = $state(false);
let error = $state("");

$effect(() => {
  if (!open) return;
  repository = "";
  branch = "main";
  displayName = "";
  error = "";
});

async function submit(event: SubmitEvent) {
  event.preventDefault();
  busy = true;
  error = "";
  try {
    await addMappingSource({ repository, branch, displayName });
    onadded();
  } catch (cause) {
    error = getErrorMessage(cause, "The mapping source could not be added");
  } finally {
    busy = false;
  }
}
</script>

<Dialog.Root bind:open>
  <Dialog.Drawer size="md">
    <Dialog.Header
      title="Add a mapping source"
      closeLabel="Close"
      disabled={busy}
      onclose={() => (open = false)}
    />
    <form
      class="flex min-h-0 flex-1 flex-col"
      onsubmit={submit}
    >
      <Dialog.Body class="grid content-start gap-3">
        <Field label="Git repository">
          <TextInput
            required
            autocomplete="off"
            placeholder="https://example.org/mappings.git"
            bind:value={repository}
          />
        </Field>
        <Field label="Branch">
          <TextInput
            required
            autocomplete="off"
            bind:value={branch}
          />
        </Field>
        <Field label="Name">
          <TextInput
            required
            autocomplete="off"
            bind:value={displayName}
          />
        </Field>
        {#if error}<Notice>{error}</Notice>{/if}
      </Dialog.Body>
      <Dialog.Footer>
        <Button
          type="submit"
          variant="primary"
          loading={busy}>Add source</Button
        >
      </Dialog.Footer>
    </form>
  </Dialog.Drawer>
</Dialog.Root>
