<script lang="ts">
import type { Snippet } from "svelte";

type Props = {
  children: Snippet;
};

let { children }: Props = $props();
</script>

<p
  role="alert"
  class="rounded-md border border-danger/25 bg-danger/5 p-3 text-danger"
>
  {@render children()}
</p>
