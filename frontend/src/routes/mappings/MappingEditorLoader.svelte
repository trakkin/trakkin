<script lang="ts">
import type { MappingDraft } from "@trakkin/mapping-editor";
import { AlertDialog } from "@trakkin/svelte";
import { getAbortSignal, onDestroy, untrack } from "svelte";
import { ApiRequestError, getErrorMessage } from "#/lib/api/client.ts";
import { listMappings, saveMapping, type MappingResult, type MappingState } from "#/lib/api/generated/client.ts";
import { mappingDraft, mappingDraftFrom } from "#/lib/api/mappings.ts";
import MappingEditor from "#/lib/components/mappings/MappingEditor.svelte";
import { closeMappingEditor, mappingEditorQuery, type MappingEditorQuery } from "#/lib/state/mapping-editor.ts";

type Props = {
  fingerprint: string;
  results: MappingResult[];
  endpoint?: string;
  onsaved: (state: MappingState) => void;
  onreload: () => Promise<string | undefined>;
};

let { fingerprint, results, endpoint, onsaved, onreload }: Props = $props();

const lifetime = new AbortController();
let open = $state(false);
let editing = $state.raw<MappingResult>();
let draft = $state.raw<MappingDraft>();
let error = $state("");
let expectedFingerprint = "";
const query = $derived(mappingEditorQuery());
const key = $derived(JSON.stringify(query));

$effect(() => {
  void key;
  open = false;
  error = "";
  const requested = untrack(() => query);
  const signal = getAbortSignal();
  if (requested) untrack(() => void prepare(requested, signal));
});

onDestroy(() => lifetime.abort());

async function prepare({ edit }: MappingEditorQuery, signal: AbortSignal) {
  expectedFingerprint = fingerprint;
  try {
    const mapping = edit ? await findMapping(edit, signal) : undefined;
    const opening = await openingDraft(mapping, signal);
    if (signal.aborted) return;
    editing = mapping;
    draft = opening;
    open = true;
  } catch (cause) {
    if (!signal.aborted) error = getErrorMessage(cause, "Couldn't load this mapping.");
  }
}

async function findMapping(mappingId: string, signal: AbortSignal) {
  const mapping =
    results.find((item) => item.mappingId === mappingId) ??
    (await listMappings({ mappingId, limit: 1 }, { signal })).items[0];
  if (!mapping) throw new Error("This mapping no longer exists.");
  return mapping;
}

async function openingDraft(mapping: MappingResult | undefined, signal: AbortSignal) {
  if (mapping) return mappingDraft(mapping.canonicalRecord, signal);
  if (endpoint) return mappingDraftFrom(endpoint, signal);
  return { text: "", form: null, entries: {} };
}

async function save(record: string) {
  try {
    onsaved(
      await saveMapping({ expectedFingerprint, record, replaces: editing?.mappingId }, { signal: lifetime.signal }),
    );
  } catch (cause) {
    if (cause instanceof ApiRequestError && cause.code === "mappings_changed")
      expectedFingerprint = (await onreload()) ?? expectedFingerprint;
    throw cause;
  }
}
</script>

{#if draft}
  <MappingEditor
    bind:open={
      () => open,
      (next) => {
        if (next) return;
        open = false;
        closeMappingEditor();
      }
    }
    {draft}
    editing={!!editing}
    onsave={save}
  />
{/if}

<AlertDialog.Root
  bind:open={
    () => !!error,
    (next) => {
      if (!next) closeMappingEditor();
    }
  }
>
  <AlertDialog.Message title="Mapping unavailable">{error}</AlertDialog.Message>
</AlertDialog.Root>
