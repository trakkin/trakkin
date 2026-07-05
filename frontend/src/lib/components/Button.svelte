<script lang="ts">
import type { HTMLButtonAttributes } from "svelte/elements";

let { children, type = "button", ...attributes }: HTMLButtonAttributes = $props();
</script>

<button
  {...attributes}
  {type}
  class="h-8 cursor-pointer rounded-md border border-accent/25 bg-accent/10 px-3 font-medium text-accent hover:bg-accent/15 disabled:cursor-not-allowed disabled:opacity-45"
>
  {@render children?.()}
</button>
