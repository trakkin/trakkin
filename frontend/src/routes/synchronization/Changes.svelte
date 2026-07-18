<script lang="ts">
import type { ChangeResponse, ItemResponse, WriteResponse } from "$/lib/api/generated/client";
import type { Snippet } from "svelte";

type Props = {
  title: string;
  changes: (ChangeResponse | WriteResponse)[];
  unmatched: ItemResponse[];
  children?: Snippet;
};

let { title, changes, unmatched, children }: Props = $props();

function verb(change: ChangeResponse | WriteResponse) {
  if (!("error" in change)) return "Mark";
  return change.error ? "Could not mark" : "Marked";
}
</script>

<div class="mb-2 flex items-center justify-between">
  <h2 class="font-medium">{title}</h2>
  {@render children?.()}
</div>
<ul class="mb-6 divide-y divide-line rounded-md border border-line bg-panel">
  {#each changes as change (`${change.item.key} ${change.destination.key}`)}
    <li class="px-4 py-3">
      {verb(change)} <strong class="font-medium">{change.destination.title}</strong> as completed
      {#if change.item.title !== change.destination.title}
        <span class="text-muted">from {change.item.title}</span>
      {/if}
      {#if "error" in change && change.error}<p class="text-danger">{change.error.message}</p>{/if}
    </li>
  {:else}
    <li class="px-4 py-3 text-muted">Both libraries agree.</li>
  {/each}
</ul>
{#if unmatched.length}
  <h2 class="mb-2 font-medium">Without a match</h2>
  <ul class="divide-y divide-line rounded-md border border-line bg-panel">
    {#each unmatched as item (item.key)}
      <li class="flex flex-wrap items-baseline justify-between gap-3 px-4 py-3">
        {item.title}
        <span class="font-mono text-xs text-muted">{item.references.join(", ")}</span>
      </li>
    {/each}
  </ul>
{/if}
