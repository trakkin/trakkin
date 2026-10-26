<script lang="ts">
import type { Item } from "$/lib/api/generated/client";
import { fieldLabel, valueLabel } from "$/lib/presentation/synchronization";
import { stateRows } from "$/routes/catalog/catalog-state";
import { ListChecks } from "@lucide/svelte";
import { Panel, SectionHeading } from "@trakkin/svelte";

type Props = { item: Item };

let { item }: Props = $props();
const rows = $derived(stateRows(item));
</script>

<section aria-label="Current state">
  <SectionHeading
    class="mb-3"
    level={3}
    icon={ListChecks}>Current state</SectionHeading
  >
  <div class="space-y-2">
    {#each rows as row (row.id)}
      <Panel class="p-3">
        <div class="text-meta text-text-muted">{fieldLabel(row.field)}</div>
        <div class="mt-1 text-label whitespace-pre-wrap wrap-anywhere">{valueLabel(row.value, row.counter)}</div>
      </Panel>
    {:else}
      <p class="py-3 text-label text-text-muted">The provider hasn't reported any tracking data for this item.</p>
    {/each}
  </div>
</section>
