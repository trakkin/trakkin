<script lang="ts">
import ArrowUpRight from "@lucide/svelte/icons/arrow-up-right";
import Link2 from "@lucide/svelte/icons/link-2";
import type { ItemIdentifier } from "#/lib/api/generated/client.ts";
import { mappingHref } from "#/lib/presentation/links.ts";

type Props = { references: (string | ItemIdentifier)[]; ordered?: boolean };

let { references, ordered = false }: Props = $props();

const identifiers = $derived(
  references.map((value) => (typeof value === "string" ? { address: value, root: value, mapped: false } : value)),
);
</script>

<svelte:element
  this={ordered ? "ol" : "ul"}
  class="divide-y divide-border-subtle"
>
  {#each identifiers as identifier, index}
    <li>
      <a
        href={mappingHref({ endpoint: identifier.root })}
        title={`Find mappings for ${identifier.root}`}
        class="group flex min-w-0 items-center gap-2 py-2 text-meta text-text-secondary hover:text-accent"
      >
        {#if ordered}
          <span class="w-3.5 shrink-0 text-center tabular-nums text-text-muted">{index + 1}</span>
        {:else}
          <Link2
            size={13}
            aria-hidden="true"
            class="shrink-0 text-text-muted"
          />
        {/if}
        <code class="min-w-0 flex-1 wrap-anywhere">{identifier.address}</code>
        {#if identifier.mapped}<span class="shrink-0 text-success">Mapped</span>{/if}
        <ArrowUpRight
          size={13}
          aria-hidden="true"
          class="shrink-0 text-text-muted group-hover:text-accent"
        />
      </a>
    </li>
  {/each}
</svelte:element>
