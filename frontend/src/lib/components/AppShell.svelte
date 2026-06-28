<script lang="ts">
import type { Snippet } from "svelte";

type Props = {
  children: Snippet;
};

let { children }: Props = $props();
</script>

<div class="flex min-h-dvh flex-col">
  <header class="flex h-12 items-center border-b border-line px-6">
    <a
      href="/"
      class="font-semibold">Trakkin</a
    >
  </header>
  <main class="mx-auto w-full max-w-6xl flex-1 p-6">{@render children()}</main>
</div>
