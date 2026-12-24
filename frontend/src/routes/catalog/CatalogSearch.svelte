<script lang="ts">
import BookOpen from "@lucide/svelte/icons/book-open";
import CircleCheck from "@lucide/svelte/icons/circle-check";
import Hash from "@lucide/svelte/icons/hash";
import Tags from "@lucide/svelte/icons/tags";
import { FilterSearch, type FilterEditor } from "@trakkin/svelte";
import { getAbortSignal } from "svelte";
import { getErrorMessage } from "#/lib/api/client.ts";
import type { ConnectionSource } from "#/lib/api/connections.ts";
import { catalogFilters, type CatalogFilter } from "#/lib/api/generated/client.ts";
import { sentenceLabel } from "#/lib/presentation/format.ts";
import { editInput, filterLabel, placeholder, suggestions } from "#/routes/catalog/filter-editor.ts";
import { decodeFilters, encodeFilters, fieldId } from "#/routes/catalog/filters.ts";

type Props = {
  source: ConnectionSource;
  text: string;
  filter: string;
  oninput: (text: string) => void;
  onsubmit: () => void;
  onfilter: (filter: string) => void;
};

let { source, text, filter, oninput, onsubmit, onfilter }: Props = $props();

let requested = $state(false);
let attempt = $state(0);
let fields = $state.raw<CatalogFilter[]>();
let loadError = $state("");
const needed = $derived(requested || !!filter);
const applied = $derived(decodeFilters(filter, fields ?? []));
const match = $derived(applied?.match ?? "all");

$effect(() => {
  if (!needed) return;
  void attempt;
  const signal = getAbortSignal();
  fields = undefined;
  loadError = "";
  void catalogFilters(source.id, { signal }).then(
    (result) => {
      if (!signal.aborted) fields = result;
    },
    (error) => {
      if (!signal.aborted) loadError = getErrorMessage(error, "Could not load filter hints.");
    },
  );
});

const icons = { catalog: BookOpen, identifiers: Hash, tracking: CircleCheck, metadata: Tags };
const editor: FilterEditor<CatalogFilter> = {
  suggestions,
  filterLabel,
  editInput,
  placeholder,
  fieldId,
  icon: (group) => icons[group],
  groupLabel: sentenceLabel,
  inputMode: ({ valueType }) =>
    valueType === "integer" || valueType === "timestamp" ? "numeric" : valueType === "decimal" ? "decimal" : "text",
};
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
  error={loadError}
  {oninput}
  {onsubmit}
  onrequest={() => {
    requested = true;
    if (loadError) attempt++;
  }}
  onfilter={(filters, mode) => onfilter(encodeFilters(filters, mode))}
/>
