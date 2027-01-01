<script lang="ts">
import type { Snippet } from "svelte";

type Props = { children: Snippet };

let { children }: Props = $props();
</script>

<div class="grid min-w-0 grid-cols-1 items-start gap-x-8 gap-y-5 @4xl:grid-cols-2">
  {@render children()}
</div>
