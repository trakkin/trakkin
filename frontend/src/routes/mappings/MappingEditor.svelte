<script lang="ts">
import { getErrorMessage } from "$/lib/api/client";
import { Upload } from "@lucide/svelte";
import { Button, Dialog, Notice, Textarea } from "@trakkin/svelte";
import { untrack } from "svelte";

type Props = {
  open: boolean;
  record: string;
  editing: boolean;
  onsave: (record: string) => Promise<void>;
};

let { open = $bindable(false), record, editing, onsave }: Props = $props();

let text = $state("");
let pending = $state<"upload" | "save">();
let failure = $state("");
let fileInput = $state<HTMLInputElement>();

$effect(() => {
  if (!open) return;
  untrack(() => {
    text = record;
    pending = undefined;
    failure = "";
  });
});

async function upload() {
  if (!fileInput) return;
  const file = fileInput.files?.[0];
  fileInput.value = "";
  if (!file || pending) return;
  failure = "";
  if (file.size > 2 * 1024 * 1024) {
    failure = "Mapping files must not exceed 2 MiB.";
    return;
  }
  pending = "upload";
  try {
    text = await file.text();
  } catch (cause) {
    failure = getErrorMessage(cause, "The mapping file could not be read.");
  } finally {
    pending = undefined;
  }
}

async function save(event: SubmitEvent) {
  event.preventDefault();
  if (pending || !text.trim()) return;
  pending = "save";
  failure = "";
  try {
    await onsave(`${text.trimEnd()}\n`);
    open = false;
  } catch (cause) {
    failure = getErrorMessage(cause, "Could not save this mapping.");
  } finally {
    pending = undefined;
  }
}
</script>

<Dialog.Root
  {open}
  onOpenChange={(value) => {
    if (value || pending !== "save") open = value;
  }}
>
  <Dialog.Drawer
    escapeKeydownBehavior={pending === "save" ? "ignore" : "close"}
    interactOutsideBehavior={pending === "save" ? "ignore" : "close"}
  >
    <Dialog.Header
      title={editing ? "Edit mapping" : "New mapping"}
      closeLabel="Close mapping editor"
      disabled={pending === "save"}
      onclose={() => (open = false)}
    />
    <Dialog.Description class="sr-only">Link the same title or episodes in two services.</Dialog.Description>
    <form
      class="flex min-h-0 flex-1 flex-col"
      onsubmit={save}
    >
      <Dialog.Body class="flex flex-col gap-3">
        <Textarea
          aria-label="Mapping DSL"
          class="min-h-48 flex-1 font-mono text-label"
          placeholder="example.library://film/2 <=> example.tracker://film/2"
          spellcheck={false}
          disabled={pending === "save"}
          bind:value={text}
        />
        {#if failure}<Notice>{failure}</Notice>{/if}
      </Dialog.Body>
      <Dialog.Footer>
        {#if !editing}
          <input
            aria-label="Mapping file"
            class="hidden"
            accept=".trk,text/plain"
            type="file"
            bind:this={fileInput}
            onchange={upload}
          />
          <Button
            class="mr-auto"
            variant="ghost"
            disabled={!!pending}
            loading={pending === "upload"}
            icon={Upload}
            onclick={() => fileInput?.click()}>Upload file</Button
          >
        {/if}
        <Button
          type="submit"
          variant="primary"
          disabled={!text.trim()}
          loading={pending === "save"}>Save mapping</Button
        >
      </Dialog.Footer>
    </form>
  </Dialog.Drawer>
</Dialog.Root>
