<script lang="ts">
import icon from "@trakkin/brand/main/icon.svg";
import type { Snippet } from "svelte";

type Props = { title: string; step?: 1 | 2; children: Snippet };

let { title, step, children }: Props = $props();

const heading = $props.id();
</script>

<section
  aria-labelledby={heading}
  class="w-full max-w-md space-y-(--section-gap) rounded-overlay border border-border-strong bg-surface-panel p-5 shadow-xl sm:p-7"
>
  <header class="space-y-4">
    <div class="flex items-center gap-2.5">
      <img
        src={icon}
        alt=""
        class="size-8"
      />
      <span class="text-heading font-semibold">Trakkin</span>
      {#if step}<span class="ml-auto text-meta text-text-muted tabular-nums">Step {step} of 2</span>{/if}
    </div>
    <h1
      id={heading}
      class="text-title font-semibold tracking-tight"
      aria-live="polite"
    >
      {title}
    </h1>
  </header>
  {@render children()}
</section>
