<script lang="ts">
import { Button, Dialog, Field, Notice, TextInput } from "@trakkin/svelte";
import { tick, untrack } from "svelte";
import { getErrorMessage } from "#/lib/api/client.ts";

type Props = {
  open: boolean;
  title: string;
  closeLabel: string;
  saveLabel: string;
  initialName?: string;
  maxlength?: number;
  onsave: (name: string) => Promise<void>;
  onclose: () => void;
  onrestorefocus?: () => void;
};

let {
  open,
  title,
  closeLabel,
  saveLabel,
  initialName = "",
  maxlength,
  onsave,
  onclose,
  onrestorefocus,
}: Props = $props();

let input = $state<HTMLInputElement>();
let name = $state("");
let busy = $state(false);
let error = $state("");
const changed = $derived(Boolean(name.trim()) && name.trim() !== initialName);

$effect(() => {
  if (!open) return;
  name = untrack(() => initialName);
  error = "";
});

async function save(event: SubmitEvent) {
  event.preventDefault();
  if (busy || !changed) return;
  busy = true;
  error = "";
  try {
    await onsave(name.trim());
    onclose();
  } catch (cause) {
    error = getErrorMessage(cause, "The name could not be saved.");
  } finally {
    busy = false;
  }
  if (error) {
    await tick();
    input?.focus();
  }
}
</script>

<Dialog.Root
  {open}
  onOpenChange={(value) => {
    if (!value && !busy) onclose();
  }}
>
  <Dialog.Drawer
    size="sm"
    escapeKeydownBehavior={busy ? "ignore" : "close"}
    interactOutsideBehavior={busy ? "ignore" : "close"}
    onOpenAutoFocus={(event) => {
      event.preventDefault();
      input?.focus();
      input?.select();
    }}
    onCloseAutoFocus={(event) => {
      if (!onrestorefocus) return;
      event.preventDefault();
      onrestorefocus();
    }}
  >
    <Dialog.Header
      {title}
      {closeLabel}
      disabled={busy}
      {onclose}
    />
    <Dialog.Description class="sr-only">
      {initialName ? `Choose a new name for ${initialName}.` : "Choose a name."}
    </Dialog.Description>
    <form
      class="flex min-h-0 flex-1 flex-col"
      onsubmit={save}
    >
      <Dialog.Body class="space-y-3">
        <Field label="Name">
          <TextInput
            bind:ref={input}
            bind:value={name}
            required
            {maxlength}
            disabled={busy}
          />
        </Field>
        {#if error}<Notice>{error}</Notice>{/if}
      </Dialog.Body>
      <Dialog.Footer>
        <Button
          variant="ghost"
          disabled={busy}
          onclick={onclose}
        >
          Cancel
        </Button>
        <Button
          type="submit"
          variant="primary"
          loading={busy}
          disabled={!changed}
        >
          {saveLabel}
        </Button>
      </Dialog.Footer>
    </form>
  </Dialog.Drawer>
</Dialog.Root>
