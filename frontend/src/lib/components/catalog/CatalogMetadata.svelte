<script lang="ts">
import type { ItemMetadata } from "#/lib/api/generated/client.ts";

type Props = { metadata: ItemMetadata };
let { metadata }: Props = $props();
const fields = $derived(Object.entries(metadata).sort(([, a], [, b]) => a.label.localeCompare(b.label)));
</script>

{#if fields.length}
  <dl class="space-y-1 text-label leading-5 wrap-anywhere">
    {#each fields as [key, field] (key)}
      <div>
        <dt class="inline text-text-muted">{field.label || key}:</dt>
        <dd class="inline whitespace-pre-line text-text-secondary">
          {field.values.map(({ value }) => String(value)).join(", ")}
        </dd>
      </div>
    {/each}
  </dl>
{/if}
