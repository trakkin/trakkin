<script lang="ts">
import { goto } from "$app/navigation";
import { page } from "$app/state";
import Database from "@lucide/svelte/icons/database";
import GitCompareArrows from "@lucide/svelte/icons/git-compare-arrows";
import Hash from "@lucide/svelte/icons/hash";
import { type FilterEditor, FilterSearch, FilterSwitch, PageToolbar } from "@trakkin/svelte";
import type { Snippet } from "svelte";
import type { MappingSourceResponse } from "#/lib/api/generated/client.ts";
import type { MappingFilters } from "#/routes/mappings/filters.ts";

type Props = {
  sources: MappingSourceResponse[];
  filters: MappingFilters;
  children: Snippet;
};

type Field = {
  name: keyof typeof icons;
  group: keyof typeof icons;
  label: string;
  operators: (typeof is)[];
  options?: { value: string; label: string }[];
};

let { sources, filters, children }: Props = $props();

const is = { label: "is", arity: "one" } as const;
const icons = { source: Database, endpoint: Hash, operator: GitCompareArrows };
const editor: FilterEditor<Field> = {
  flat: true,
  suggestions(fields, step, input) {
    const needle = input.trim().toLowerCase();
    const matches = (label: string) => label.toLowerCase().includes(needle);
    if (!step || step.kind === "fields")
      return fields
        .filter((field) => matches(field.label))
        .map((field) => ({
          label: field.label,
          group: field.group,
          detail: field.name === "endpoint" ? "Exact match" : undefined,
          choose: () => ({ kind: "value", field, operator: is }),
        }));
    const field = step.field;
    return (field.options ?? (needle ? [{ label: input, value: input }] : []))
      .filter((option) => matches(option.label) || matches(option.value))
      .map(({ value, label }) => ({ label, choose: () => ({ field, operator: is, values: [value] }) }));
  },
  placeholder: (step) => (step.kind === "fields" ? "Find a filter" : step.field.label),
  icon: (group) => icons[group],
  editInput: ({ field, values }) => (field.options ? "" : values[0]),
  filterLabel: ({ field, values }) =>
    field.label + ": " + (field.options?.find((item) => item.value === values[0])?.label ?? values[0]),
};
const appliedText = $derived(page.url.searchParams.get("q") ?? "");
let text = $derived(appliedText);
const fields = $derived<Field[]>([
  {
    name: "source",
    group: "source",
    label: "Source",
    operators: [is],
    options: sources.map(({ id, displayName }) => ({
      value: id,
      label: id === "local" ? "Local changes" : displayName,
    })),
  },
  {
    name: "operator",
    group: "operator",
    label: "Relationship",
    operators: [is],
    options: [
      { value: "equivalence", label: "Equivalence" },
      { value: "implication", label: "Implication" },
    ],
  },
  { name: "endpoint", group: "endpoint", label: "Reference", operators: [is] },
]);
const applied = $derived(
  fields.flatMap((field) => {
    const value = filters[field.name];
    return value ? [{ field, operator: is, values: [value] }] : [];
  }),
);
$effect(() => {
  if (text === appliedText) return;
  const timer = setTimeout(() => update(applied, filters.catalogOnly, true), 250);
  return () => clearTimeout(timer);
});

function update(conditions = applied, catalog = filters.catalogOnly, replace = false) {
  const url = new URL(page.url.href);
  for (const field of fields) url.searchParams.delete(field.name);
  for (const { field, values } of conditions) url.searchParams.set(field.name, values[0]);
  if (catalog) url.searchParams.delete("catalog");
  else url.searchParams.set("catalog", "false");
  if (text.trim()) url.searchParams.set("q", text);
  else url.searchParams.delete("q");
  if (url.search !== page.url.search) void goto(url, { reset: false, replace });
}
</script>

<PageToolbar label="Mapping filters">
  <div class="@container">
    <div class="flex min-w-0 flex-wrap items-center gap-2">
      <FilterSearch
        class="basis-full @xl:flex-1"
        label="Mappings"
        placeholder="Search records and notes"
        {text}
        {fields}
        filters={applied}
        {editor}
        oninput={(value) => (text = value)}
        onsubmit={() => update()}
        onfilter={(conditions) => update(conditions)}
      />
      <FilterSwitch
        label="In catalog"
        checked={!!filters.catalogOnly}
        onCheckedChange={(checked) => update(applied, checked)}
      />
      <div class="ml-auto">{@render children()}</div>
    </div>
  </div>
</PageToolbar>
