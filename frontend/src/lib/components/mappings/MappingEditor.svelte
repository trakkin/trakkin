<script lang="ts">
import { resolve } from "$app/paths";
import Upload from "@lucide/svelte/icons/upload";
import { MappingEditor, type MappingDraft, type MappingEditorSource } from "@trakkin/mapping-editor";
import { Button } from "@trakkin/svelte";
import { getAbortSignal, untrack } from "svelte";
import { getErrorMessage } from "#/lib/api/client.ts";
import { loadLibraryDirectory } from "#/lib/api/library-directory.ts";
import { mappingEditorSource, mappingLibraries } from "#/lib/api/mappings.ts";

type Props = {
  open: boolean;
  draft: MappingDraft;
  editing?: boolean;
  source?: MappingEditorSource;
  onsave: (record: string) => Promise<void>;
};

let { open = $bindable(false), draft, editing = false, source, onsave }: Props = $props();

let allLibraries = $state.raw<MappingEditorSource>(mappingEditorSource);
let uploaded = $state<MappingDraft>();
let pending = $state<"upload" | "save">();
let error = $state("");
let fileInput = $state<HTMLInputElement>();

$effect(() => {
  if (!open) return;
  untrack(() => {
    uploaded = undefined;
    pending = undefined;
    error = "";
  });
});

$effect(() => {
  if (open && !source) void loadLibraries(getAbortSignal());
});

async function loadLibraries(signal: AbortSignal) {
  try {
    const { libraries } = await loadLibraryDirectory(signal);
    if (signal.aborted) return;
    allLibraries = { ...mappingEditorSource, sources: { ...mappingLibraries(libraries), all: "All libraries" } };
  } catch {
    // The editor can search without a list of libraries.
  }
}

async function upload() {
  if (!fileInput) return;
  const file = fileInput.files?.[0];
  fileInput.value = "";
  if (!file || pending) return;
  error = "";
  if (file.size > 2 * 1024 * 1024) {
    error = "Mapping files must not exceed 2 MiB.";
    return;
  }
  pending = "upload";
  try {
    uploaded = { text: await file.text(), form: null, entries: {} };
  } catch (cause) {
    error = getErrorMessage(cause, "Couldn't read the mapping file.");
  } finally {
    pending = undefined;
  }
}

async function save(record: string) {
  if (pending) return;
  pending = "save";
  error = "";
  try {
    await onsave(record);
    open = false;
  } catch (cause) {
    error = getErrorMessage(cause, "Couldn't save this mapping.");
  } finally {
    pending = undefined;
  }
}
</script>

<MappingEditor
  bind:open
  title={editing ? "Edit mapping" : "New mapping"}
  base={resolve("/")}
  source={source ?? allLibraries}
  draft={uploaded ?? draft}
  multiple={!editing}
  busy={pending === "save"}
  {error}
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
      {editing ? "Save changes" : "Create mapping"}
    </Button>
  {/snippet}
</MappingEditor>
