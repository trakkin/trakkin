<script lang="ts">
import { MediaArtwork } from "@trakkin/svelte";
import type { Artwork } from "#/lib/api/generated/client.ts";
import { artworkImages } from "#/lib/presentation/artwork.ts";

type Props = { artwork: Artwork; title: string; nested?: boolean };

let { artwork, title, nested = false }: Props = $props();

const shape = $derived.by(() => {
  if (nested && artwork.landscape) return "landscape";
  if (artwork.portrait) return "portrait";
  if (artwork.square) return "square";
  return artwork.landscape || nested ? "landscape" : "portrait";
});
</script>

<MediaArtwork
  frame="thumbnail"
  {shape}
  images={artworkImages(artwork, shape)}
  class={["shrink-0", shape === "landscape" ? "w-14 sm:w-16" : nested ? "w-7" : "w-9 sm:w-10"]}
>
  {#snippet placeholder()}
    <span
      aria-hidden="true"
      class="text-heading font-semibold text-text-muted uppercase"
    >
      {Array.from(title)[0]}
    </span>
  {/snippet}
</MediaArtwork>
