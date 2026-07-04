<script lang="ts">
import { listItems, listSources } from "$/lib/api";
import Notice from "$/lib/components/Notice.svelte";
import type { PageProps as Props } from "$/routes/connections/[id]/sources/[source]/$types";
import Check from "@lucide/svelte/icons/check";

let { params }: Props = $props();

async function load({ id, source }: typeof params) {
  const [sources, items] = await Promise.all([listSources(id), listItems(id, source)]);
  return { name: sources.find(({ key }) => key === source)?.name ?? source, items };
}

const library = $derived(load(params));
</script>

<svelte:head>
  {#await library then { name }}
    <title>{name} &middot; Trakkin</title>
  {:catch}
    <title>Trakkin</title>
  {/await}
</svelte:head>

{#await library}
  <p class="text-muted">Loading&hellip;</p>
{:then { name, items }}
  <h1 class="mb-4 text-xl font-semibold">{name}</h1>
  <table class="w-full border-collapse text-left">
    <thead class="text-muted">
      <tr class="border-b border-line">
        <th class="py-2 pr-4 font-medium">Title</th>
        <th class="py-2 pr-4 font-medium">References</th>
        <th class="py-2 font-medium">Completed</th>
      </tr>
    </thead>
    <tbody>
      {#each items as item (item.key)}
        <tr class="border-b border-line">
          <td class="py-2 pr-4">{item.title}</td>
          <td class="py-2 pr-4 font-mono text-xs text-muted">{item.references.join(", ")}</td>
          <td class="py-2">
            {#if item.completed}<Check
                size={16}
                aria-label="Completed"
                class="text-accent"
              />{/if}
          </td>
        </tr>
      {:else}
        <tr>
          <td
            colspan="3"
            class="py-6 text-center text-muted">This library is empty.</td
          >
        </tr>
      {/each}
    </tbody>
  </table>
{:catch error}
  <Notice>{error.message}</Notice>
{/await}
