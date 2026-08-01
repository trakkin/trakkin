<script lang="ts">
import type { ChangeResponse, UnmatchedResponse, WriteResponse } from "$/lib/api/generated/client";
import { describe } from "$/lib/fields";
import type { Snippet } from "svelte";

type Props = {
  title: string;
  changes: (ChangeResponse | WriteResponse)[];
  unmatched: UnmatchedResponse[];
  children?: Snippet;
};

let { title, changes, unmatched, children }: Props = $props();

function verb(change: ChangeResponse | WriteResponse) {
  if (!("error" in change)) return "Set";
  return change.error ? "Could not set" : "Set";
}

function origin({ contributors, destination }: ChangeResponse) {
  if (contributors.length > 1) return `from ${contributors.length} items`;
  const [item] = contributors;
  return item.title === destination.title ? "" : `from ${item.title}`;
}
</script>

<div class="mb-2 flex items-center justify-between">
  <h2 class="font-medium">{title}</h2>
  {@render children?.()}
</div>
<ul class="mb-6 divide-y divide-line rounded-md border border-line bg-panel">
  {#each changes as change (change.destination.key)}
    <li class="px-4 py-3">
      {verb(change)} <strong class="font-medium">{change.destination.title}</strong> to {change.fields
        .map(describe)
        .join(", ")}
      <span class="text-muted">{origin(change)}</span>
      {#if "error" in change && change.error}<p class="text-danger">{change.error.message}</p>{/if}
    </li>
  {:else}
    <li class="px-4 py-3 text-muted">Both libraries agree.</li>
  {/each}
</ul>
{#if unmatched.length}
  <h2 class="mb-2 font-medium">Without a match</h2>
  <ul class="divide-y divide-line rounded-md border border-line bg-panel">
    {#each unmatched as { item, count } (item.key)}
      <li class="flex flex-wrap items-baseline justify-between gap-3 px-4 py-3">
        <span>
          {item.title}
          {#if count > 1}<span class="text-muted">{count} items</span>{/if}
        </span>
        <span class="font-mono text-xs text-muted">{item.addresses.join(", ")}</span>
      </li>
    {/each}
  </ul>
{/if}
