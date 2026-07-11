<script lang="ts">
import { resolve } from "$app/paths";
import { page } from "$app/state";
import type { Snippet } from "svelte";

type Props = {
  children: Snippet;
};

let { children }: Props = $props();

const navigation = [
  { href: resolve("/"), label: "Libraries" },
  { href: resolve("/connections"), label: "Connections" },
  { href: resolve("/synchronization"), label: "Synchronization" },
];
</script>

<div class="flex min-h-dvh flex-col">
  <header class="flex h-12 items-center gap-6 border-b border-line px-6">
    <a
      href={resolve("/")}
      class="font-semibold">Trakkin</a
    >
    <nav class="flex gap-4 text-muted">
      {#each navigation as { href, label } (href)}
        <a
          {href}
          aria-current={page.url.pathname === href ? "page" : undefined}
          class="hover:text-text aria-[current=page]:text-accent">{label}</a
        >
      {/each}
    </nav>
  </header>
  <main class="mx-auto w-full max-w-6xl flex-1 p-6">{@render children()}</main>
</div>
