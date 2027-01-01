<script lang="ts">
import ArrowRight from "@lucide/svelte/icons/arrow-right";

type Props = {
  highlight?: boolean;
  changes: { key: string; label: string; before?: string; after: string; cleared: boolean }[];
};

let { changes, highlight = false }: Props = $props();
</script>

{#if changes.length}
  <dl class="min-w-0 space-y-1 text-label tabular-nums max-sm:w-full">
    {#each changes as change (change.key)}
      {const long = $derived(
        change.key === "note" ||
          (change.before?.length ?? 0) + change.after.length > 55 ||
          /[\r\n]/.test((change.before ?? "") + change.after),
      )}
      <div
        class={[
          "flex min-w-0 gap-x-3 gap-y-1 wrap-anywhere",
          long ? "flex-col" : "flex-wrap items-center justify-between",
        ]}
      >
        <dt class="text-meta text-text-muted">{change.label}</dt>
        {#if change.before !== undefined}
          <dd class={["whitespace-pre-wrap text-text-muted", long ? "line-through" : "ml-auto"]}>
            <span class="sr-only">Before:&nbsp;</span>{change.before}
          </dd>
        {/if}
        <dd
          class={[
            "flex min-w-0 items-baseline gap-2 font-medium",
            change.cleared ? "text-warning" : "text-text-primary",
          ]}
        >
          {#if !long && change.before !== undefined}
            <ArrowRight
              size={13}
              aria-hidden="true"
              class="shrink-0 self-center text-text-muted"
            />
          {/if}
          <span
            class={[
              "min-w-0 whitespace-pre-wrap",
              !long && "min-w-[2ch] text-right",
              highlight &&
                !long && [
                  "rounded-control px-2 py-0.5 font-semibold",
                  change.cleared ? "bg-warning/10 text-warning" : "bg-accent/10 text-accent",
                ],
            ]}
          >
            <span class="sr-only">After:&nbsp;</span>{change.after}
          </span>
        </dd>
      </div>
    {/each}
  </dl>
{/if}
