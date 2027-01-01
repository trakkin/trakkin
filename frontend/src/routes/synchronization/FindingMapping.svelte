<script lang="ts">
import type { MappingDraft } from "@trakkin/mapping-editor";
import { Notice } from "@trakkin/svelte";
import { filterBy } from "@trakkin/svelte/filters";
import { getAbortSignal } from "svelte";
import { getErrorMessage } from "#/lib/api/client.ts";
import { getMappingState, listItems, saveMapping, type FindingItem } from "#/lib/api/generated/client.ts";
import type { LibraryDirectoryEntry } from "#/lib/api/library-directory.ts";
import { mappingDraftFrom, mappingEditorSource, mappingLibraries } from "#/lib/api/mappings.ts";
import MappingEditor from "#/lib/components/mappings/MappingEditor.svelte";

type Props = {
  item?: FindingItem;
  libraryId?: string | null;
  destinations: LibraryDirectoryEntry[];
  onsaved: (item: FindingItem) => void;
};

let { item = $bindable(), libraryId, destinations, onsaved }: Props = $props();

let draft = $state.raw<MappingDraft>();
let query = $state("");
let open = $state(false);
let error = $state("");
const source = $derived({ ...mappingEditorSource, sources: mappingLibraries(destinations), query });

$effect(() => {
  if (item) void prepare(item, getAbortSignal());
});

async function prepare(next: FindingItem, signal: AbortSignal) {
  error = "";
  try {
    const loaded = await Promise.all([mappingDraftFrom(next.reference ?? "", signal), searchTitle(next, signal)]);
    if (signal.aborted) return;
    [draft, query] = loaded;
    open = true;
  } catch (cause) {
    if (signal.aborted) return;
    error = getErrorMessage(cause, "Couldn't start a mapping for this item.");
    item = undefined;
  }
}

// Search only finds top-level entries. Start with the ancestor title for nested items.
async function searchTitle({ itemKey, title }: FindingItem, signal: AbortSignal) {
  if (!libraryId || !itemKey) return title ?? "";
  const { entries } = await listItems(
    libraryId,
    { descendants: true, filter: filterBy("key", "eq", itemKey), limit: 1 },
    { signal },
  );
  return entries[0]?.ancestors[0]?.title ?? title ?? "";
}

async function save(record: string) {
  const { fingerprint } = await getMappingState();
  await saveMapping({ expectedFingerprint: fingerprint, record });
  if (item) onsaved(item);
}
</script>

{#if error}<Notice>{error}</Notice>{/if}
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
