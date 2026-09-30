<script lang="ts">
import { ArrowLeft, ChevronRight } from "@lucide/svelte";
import { IconButton } from "@trakkin/svelte";

type Crumb = { label: string; name: string; select: () => void };
type Props = { crumbs: Crumb[]; onback: () => void };

let { crumbs, onback }: Props = $props();
const parents = $derived(crumbs.slice(0, -1));
const current = $derived(crumbs.at(-1));
</script>

<nav
  aria-label="Catalog hierarchy"
  class="control-group min-w-0 flex-1"
>
  <IconButton
    size="sm"
    label="Back one catalog level"
    icon={ArrowLeft}
    onclick={onback}
  />
  {#each parents as crumb}
    <button
      type="button"
      class="min-w-0 cursor-pointer truncate rounded-control px-1.5 py-1 text-label text-text-muted hover:bg-white/4 hover:text-text-primary"
      title={crumb.label}
      aria-label={crumb.name}
      onclick={crumb.select}>{crumb.label}</button
    >
    <ChevronRight
      size={12}
      class="shrink-0 text-text-disabled"
      aria-hidden="true"
    />
  {/each}
  {#if current}
    <span
      aria-current="page"
      tabindex="-1"
      class="min-w-0 truncate rounded-control text-label font-semibold text-text-primary"
      title={current.label}>{current.label}</span
    >
  {/if}
</nav>
