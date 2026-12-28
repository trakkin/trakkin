<script lang="ts">
import type { MappingDraft } from "@trakkin/mapping-editor";
import { Notice } from "@trakkin/svelte";
import { filterBy } from "@trakkin/svelte/filters";
import { getAbortSignal } from "svelte";
import { getErrorMessage } from "#/lib/api/client.ts";
import { getCatalog, mappingState, saveMapping, type FindingItem } from "#/lib/api/generated/client.ts";
import { mappingDraftFrom, mappingEditorSource, mappingLibraries } from "#/lib/api/mappings.ts";
import type { SourceDirectoryEntry } from "#/lib/api/source-directory.ts";
import MappingEditor from "#/lib/components/mappings/MappingEditor.svelte";
import { sessionRequest } from "#/lib/state/session.ts";

type Props = {
  item?: FindingItem;
  sourceId?: string | null;
  destinations: SourceDirectoryEntry[];
  onsave: (item: FindingItem) => void;
};

let { item = $bindable(), sourceId, destinations, onsave }: Props = $props();

let draft = $state.raw<MappingDraft>();
let query = $state("");
let open = $state(false);
let failure = $state("");
const scope = sessionRequest().signal;
const source = $derived({ ...mappingEditorSource, sources: mappingLibraries(destinations), query });

$effect(() => {
  if (item) void prepare(item, getAbortSignal());
});

async function prepare(next: FindingItem, signal: AbortSignal) {
  failure = "";
  try {
    const loaded = await Promise.all([mappingDraftFrom(next.reference ?? "", signal), searchTitle(next, signal)]);
    if (signal.aborted) return;
    [draft, query] = loaded;
    open = true;
  } catch (cause) {
    if (signal.aborted) return;
    failure = getErrorMessage(cause, "Could not start a mapping for this item.");
    item = undefined;
  }
}

/** A search only finds top-level entries, so a nested item starts with the title of the one that holds it. */
async function searchTitle({ itemKey, title }: FindingItem, signal: AbortSignal) {
  if (!sourceId || !itemKey) return title ?? "";
  const { entries } = await getCatalog(
    sourceId,
    { descendants: true, filter: filterBy("key", "eq", itemKey), limit: 1 },
    { signal },
  );
  return entries[0]?.ancestors[0]?.title ?? title ?? "";
}

async function save(record: string) {
  const { fingerprint } = await mappingState({ signal: scope });
  await saveMapping({ expectedFingerprint: fingerprint, record }, { signal: scope });
  if (item) onsave(item);
}
</script>

{#if failure}<Notice>{failure}</Notice>{/if}
{#if draft}
  <MappingEditor
    bind:open={
      () => open,
      (next) => {
        open = next;
        if (!next) item = undefined;
      }
    }
    {draft}
    {source}
    onsave={save}
  />
{/if}
