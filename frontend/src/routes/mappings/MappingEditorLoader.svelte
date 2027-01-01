<script lang="ts">
import type { MappingDraft } from "@trakkin/mapping-editor";
import { AlertDialog } from "@trakkin/svelte";
import { getAbortSignal, onDestroy, untrack } from "svelte";
import { ApiRequestError, getErrorMessage } from "#/lib/api/client.ts";
import {
  type MappingResult,
  type MappingStateResponse as MappingState,
  queryMappings,
  saveMapping,
} from "#/lib/api/generated/client.ts";
import { mappingDraft, mappingDraftFrom } from "#/lib/api/mappings.ts";
import MappingEditor from "#/lib/components/mappings/MappingEditor.svelte";
import { closeMappingEditor, mappingEditorQuery, type MappingEditorQuery } from "#/lib/state/mapping-editor.ts";

type Props = {
  fingerprint: string;
  /** The mappings on this page, which don't have to be loaded again. */
  claims: MappingResult[];
  /** Fills in one side of a new mapping. */
  endpoint?: string;
  onsaved: (state: MappingState) => void;
  /** Loads the current mappings and returns their fingerprint. */
  onreload: () => Promise<string | undefined>;
};

let { fingerprint, claims, endpoint, onsaved, onreload }: Props = $props();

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
    const claim = edit ? await findClaim(edit, signal) : undefined;
    const opening = await openingDraft(claim, signal);
    if (signal.aborted) return;
    editing = claim;
    draft = opening;
    open = true;
  } catch (cause) {
    if (!signal.aborted) error = getErrorMessage(cause, "Couldn't load this mapping.");
  }
}

async function findClaim(claimId: string, signal: AbortSignal) {
  const claim =
    claims.find((item) => item.claimId === claimId) ??
    (await queryMappings({ claimId, limit: 1 }, { signal })).items[0];
  if (!claim) throw new Error("This mapping no longer exists.");
  return claim;
}

async function openingDraft(claim: MappingResult | undefined, signal: AbortSignal) {
  if (claim) return mappingDraft(claim.canonicalRecord, signal);
  if (endpoint) return mappingDraftFrom(endpoint, signal);
  return { text: "", form: null, entries: {} };
}

async function save(record: string) {
  try {
    onsaved(
      await saveMapping({ expectedFingerprint, record, replaces: editing?.claimId }, { signal: lifetime.signal }),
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
