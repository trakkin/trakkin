<script lang="ts">
import ArrowRight from "@lucide/svelte/icons/arrow-right";

type Props = { changes: { key: string; label: string; before: string; after: string; cleared: boolean }[] };
let { changes }: Props = $props();
</script>

{#if changes.length}
  <dl
    class="@container divide-y divide-border-subtle overflow-hidden rounded-control border border-border-subtle bg-surface-canvas/30 text-label tabular-nums"
  >
    {#each changes as change (change.key)}
      <div
        class="grid grid-cols-[minmax(0,1fr)_auto_minmax(0,1fr)] items-center gap-x-2 gap-y-1 px-3 py-2 wrap-anywhere @md:grid-cols-[minmax(0,1.1fr)_minmax(0,1fr)_auto_minmax(0,1fr)] @md:gap-x-3"
      >
        <dt class="col-span-full text-meta font-medium text-text-secondary @md:col-auto @md:text-label">
          {change.label}
        </dt>
        <dd class="text-text-muted whitespace-pre-wrap"><span class="sr-only">Before:&nbsp;</span>{change.before}</dd>
        <dd
          class={[
            "col-span-2 grid grid-cols-subgrid items-center font-medium",
            change.cleared ? "text-warning" : "text-text-primary",
          ]}
        >
          <ArrowRight
            size={14}
            aria-hidden="true"
            class="text-text-disabled"
          />
          <span class="whitespace-pre-wrap"><span class="sr-only">After:&nbsp;</span>{change.after}</span>
        </dd>
      </div>
    {/each}
  </dl>
{/if}
