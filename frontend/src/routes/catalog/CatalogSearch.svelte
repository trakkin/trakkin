<script lang="ts">
import BookOpen from "@lucide/svelte/icons/book-open";
import CircleCheck from "@lucide/svelte/icons/circle-check";
import Hash from "@lucide/svelte/icons/hash";
import Tags from "@lucide/svelte/icons/tags";
import { FilterSearch } from "@trakkin/svelte";
import { decodeFilters, encodeFilters, filterEditor } from "@trakkin/svelte/filters";
import { sentenceLabel } from "@trakkin/svelte/format";
import { getAbortSignal } from "svelte";
import { getErrorMessage } from "#/lib/api/client.ts";
import type { ConnectionSource } from "#/lib/api/connections.ts";
import { catalogFilters, type CatalogFilter } from "#/lib/api/generated/client.ts";
import { limits, parseValue } from "#/routes/catalog/filters.ts";

type Props = {
  source: ConnectionSource;
  text: string;
  filter: string;
  oninput: (text: string) => void;
  onsubmit: () => void;
  onfilter: (filter: string) => void;
};

let { source, text, filter, oninput, onsubmit, onfilter }: Props = $props();

const icons = { catalog: BookOpen, identifiers: Hash, tracking: CircleCheck, metadata: Tags };
const editor = filterEditor<CatalogFilter>({
  parseValue,
  icon: (group) => icons[group],
  groupLabel: sentenceLabel,
});
let requested = $state(false);
let revision = $state(0);
let fields = $state.raw<CatalogFilter[]>();
let error = $state("");
const needed = $derived(requested || !!filter);
const applied = $derived(decodeFilters(filter, fields ?? [], limits));
const match = $derived(applied?.match ?? "all");

$effect(() => {
  if (!needed) return;
  void revision;
  void loadFields(source.id, getAbortSignal());
});

async function loadFields(sourceId: string, signal: AbortSignal) {
  fields = undefined;
  error = "";
  try {
    const result = await catalogFilters(sourceId, { signal });
    if (!signal.aborted) fields = result;
  } catch (cause) {
    if (!signal.aborted) error = getErrorMessage(cause, "Couldn't load filter hints.");
  }
}
</script>

<FilterSearch
  label="Catalog"
  class="basis-full @md:flex-1"
  placeholder="Search titles"
  maxlength={2048}
  {editor}
  {text}
  {fields}
  {match}
  filters={applied?.filters ?? null}
  {error}
  {oninput}
  {onsubmit}
  onrequest={() => {
    requested = true;
    if (error) revision++;
  }}
  onfilter={(filters, mode) => onfilter(encodeFilters(filters, mode, limits))}
/>
