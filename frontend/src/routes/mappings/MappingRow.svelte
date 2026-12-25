<script lang="ts">
import Library from "@lucide/svelte/icons/library";
import { MappingOperator } from "@trakkin/mapping-editor";
import { Chip, MediaArtwork } from "@trakkin/svelte";
import type { MappingResult } from "#/lib/api/generated/client.ts";
import { artworkImages } from "#/lib/presentation/artwork.ts";
import { mappingSides, type MappingSide } from "#/lib/presentation/mappings.ts";

type Props = { claim: MappingResult; source: string; selected: boolean; onselect: () => void };

let { claim, source, selected, onselect }: Props = $props();

const [left, right] = $derived(mappingSides(claim));
</script>

{#snippet side([shown, ...others]: MappingSide[], position: string)}
  {const { item, reference, title, coverage } = $derived(shown)}
  <span class={["flex min-w-0 items-center gap-3", position, claim.rejected && "opacity-60"]}>
    <MediaArtwork
      frame="thumbnail"
      class="w-7 shrink-0 @max-xl:hidden"
      images={item?.direct ? artworkImages(item.artwork, "portrait") : []}
    >
      {#snippet placeholder()}
        <Library
          size={12}
          aria-hidden="true"
        />
      {/snippet}
    </MediaArtwork>
    <span class="flex min-w-0 items-baseline gap-2 @xl:block">
      <span class="flex min-w-0 items-center gap-1.5">
        <span
          class={["truncate", title === reference ? "font-mono text-meta text-text-secondary" : "font-medium"]}
          {title}
        >
          {title}
        </span>
        {#if others.length}<Chip size="xs">+{others.length}</Chip>{/if}
      </span>
      <span
        class="block min-w-0 truncate text-meta text-text-muted tabular-nums @max-xl:shrink-0"
        title={coverage}
      >
        {coverage}
      </span>
    </span>
  </span>
{/snippet}

<li class={["interactive-row", selected && "bg-accent/8 shadow-[inset_2px_0_var(--accent)]"]}>
  <button
    type="button"
    aria-pressed={selected}
    class="page-gutter mapping-row h-14 w-full cursor-pointer text-left text-label outline-none focus-visible:ring-2 focus-visible:ring-accent focus-visible:ring-inset"
    onclick={onselect}
  >
    <span
      class="grid min-w-0 grid-cols-[auto_minmax(0,1fr)] items-center gap-x-3 @xl:grid-cols-[minmax(0,1fr)_3.5rem_minmax(0,1fr)]"
    >
      {@render side(left, "col-start-2 @xl:col-start-1")}
      <span class="row-span-2 row-start-1 text-center @xl:col-start-2 @xl:row-span-1">
        <MappingOperator value={claim.form.operator} />
      </span>
      {@render side(right, "col-start-2 @xl:col-start-3")}
    </span>
    <span
      class="truncate text-meta text-text-muted @max-4xl:hidden"
      title={source}
    >
      {source}
    </span>
    <Chip
      size="inline"
      class="justify-self-start"
      tone={claim.rejected ? "neutral" : "success"}
      status
    >
      {claim.rejected ? "Excluded" : "Valid"}
    </Chip>
  </button>
</li>
