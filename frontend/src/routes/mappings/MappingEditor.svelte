<script lang="ts">
import { resolve } from "$app/paths";
import Upload from "@lucide/svelte/icons/upload";
import { MappingEditor, type MappingDraft, type MappingEditorSource } from "@trakkin/mapping-editor";
import { Button } from "@trakkin/svelte";
import { untrack } from "svelte";
import { getErrorMessage } from "#/lib/api/client.ts";
import { mappingEditorSource, mappingLibraries } from "#/lib/api/mappings.ts";

type Props = {
  open: boolean;
  draft: MappingDraft;
  editing: boolean;
  onsave: (record: string) => Promise<void>;
};

let { open = $bindable(false), draft, editing, onsave }: Props = $props();

let libraries = $state.raw<MappingEditorSource["sources"]>();
let uploaded = $state<MappingDraft>();
let pending = $state<"upload" | "save">();
let failure = $state("");
let fileInput = $state<HTMLInputElement>();
const source = $derived({ ...mappingEditorSource, sources: libraries });

$effect(() => {
  if (!open) return;
  untrack(() => {
    uploaded = undefined;
    pending = undefined;
    failure = "";
  });
  const controller = new AbortController();
  void mappingLibraries(controller.signal)
    .then((loaded) => {
      if (!controller.signal.aborted) libraries = loaded;
    })
    .catch(() => {});
  return () => controller.abort();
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
    uploaded = { text: await file.text(), form: null, entries: {} };
  } catch (cause) {
    failure = getErrorMessage(cause, "The mapping file could not be read.");
  } finally {
    pending = undefined;
  }
}

async function save(record: string) {
  if (pending) return;
  pending = "save";
  failure = "";
  try {
    await onsave(record);
    open = false;
  } catch (cause) {
    failure = getErrorMessage(cause, "Could not save this mapping.");
  } finally {
    pending = undefined;
  }
}
</script>

<MappingEditor
  bind:open
  title={editing ? "Edit mapping" : "New mapping"}
  base={resolve("/")}
  {source}
  draft={uploaded ?? draft}
  multiple={!editing}
  busy={pending === "save"}
  {failure}
>
  {#snippet actions()}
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
        size="sm"
        variant="ghost"
        disabled={!!pending}
        loading={pending === "upload"}
        icon={Upload}
        onclick={() => fileInput?.click()}
      >
        Upload file
      </Button>
    {/if}
  {/snippet}
  {#snippet footer({ record, checking })}
    <Button
      variant="primary"
      disabled={!record || checking}
      loading={pending === "save"}
      onclick={() => record && void save(record)}
    >
      Save mapping
    </Button>
  {/snippet}
</MappingEditor>
