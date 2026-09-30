<script lang="ts">
import type { MappingSourceResponse } from "$/lib/api/generated/client";
import type { MappingFilters } from "$/lib/api/mappings";
import { goto } from "$app/navigation";
import { page } from "$app/state";
import { X } from "@lucide/svelte";
import { Button, FilterSwitch, SearchToolbar, Select } from "@trakkin/svelte";
import type { Snippet } from "svelte";

type Props = {
  sources: MappingSourceResponse[];
  filters: MappingFilters;
  children: Snippet;
};

let { sources, filters: applied, children }: Props = $props();
const appliedText = $derived(page.url.searchParams.get("q") ?? "");
let text = $derived(appliedText);

const relationships = [
  { value: "all", label: "All relationships" },
  { value: "equivalence", label: "Equivalence" },
  { value: "implication", label: "Implication" },
];
const origins = $derived([
  { value: "all", label: "All sources" },
  ...sources.map(({ id, displayName }) => ({ value: id, label: id === "local" ? "Local changes" : displayName })),
]);

function filter(name: "source" | "operator" | "endpoint" | "catalog" | "q", value = "", replaceState = false) {
  const url = new URL(page.url);
  if (value) url.searchParams.set(name, value);
  else url.searchParams.delete(name);
  void goto(url, { keepFocus: true, noScroll: true, replaceState });
}

$effect(() => {
  if (text === appliedText) return;
  const timer = setTimeout(() => filter("q", text.trim(), true), 250);
  return () => clearTimeout(timer);
});
</script>

<SearchToolbar
  label="Mapping filters"
  searchLabel="Search mappings"
  placeholder="Search records and notes"
  bind:value={text}
>
  {#snippet filters()}
    <Select
      ariaLabel="Source"
      class="min-w-0 flex-1 sm:w-44 sm:flex-none"
      items={origins}
      value={applied.source ?? "all"}
      onValueChange={(value) => filter("source", value === "all" ? "" : value)}
    />
    <Select
      ariaLabel="Relationship"
      class="min-w-0 flex-1 sm:w-44 sm:flex-none"
      items={relationships}
      value={applied.operator ?? "all"}
      onValueChange={(value) => filter("operator", value === "all" ? "" : value)}
    />
    <FilterSwitch
      label="In catalog"
      checked={!!applied.catalogOnly}
      onCheckedChange={(checked) => filter("catalog", checked ? "true" : "")}
    />
    {#if applied.endpoint}
      <Button
        size="sm"
        variant="ghost"
        icon={X}
        aria-label={`Remove reference ${applied.endpoint}`}
        onclick={() => filter("endpoint")}><code class="max-w-60 truncate">{applied.endpoint}</code></Button
      >
    {/if}
  {/snippet}
  {#snippet actions()}{@render children()}{/snippet}
</SearchToolbar>
