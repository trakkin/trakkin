<script lang="ts">
import { mappingHref } from "$/lib/api/mappings";
import { ArrowUpRight, Link2 } from "@lucide/svelte";

type Props = { references: string[] };
let { references }: Props = $props();
</script>

<ul class="divide-y divide-border-subtle">
  {#each references as reference}
    <li>
      <a
        href={mappingHref(reference)}
        title={`Find mappings for ${reference}`}
        class="group flex min-w-0 items-center gap-2 py-2 text-meta text-text-secondary hover:text-accent"
      >
        <Link2
          size={13}
          aria-hidden="true"
          class="shrink-0 text-text-muted"
        />
        <code class="min-w-0 flex-1 wrap-anywhere">{reference}</code>
        <ArrowUpRight
          size={13}
          aria-hidden="true"
          class="shrink-0 text-text-muted group-hover:text-accent"
        />
      </a>
    </li>
  {/each}
</ul>
