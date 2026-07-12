<script lang="ts">
import type { HTMLInputAttributes } from "svelte/elements";

type Props = HTMLInputAttributes & {
  label: string;
  problem?: string;
};

let { label, problem, value = $bindable(), ...attributes }: Props = $props();
</script>

<label class="grid gap-1">
  <span class="text-muted">{label}</span>
  <input
    {...attributes}
    bind:value
    aria-invalid={problem ? true : undefined}
    class="h-8 rounded-md border border-line bg-canvas px-2 placeholder:text-muted/60 aria-invalid:border-danger"
  />
  {#if problem}<span class="text-danger">{problem}</span>{/if}
</label>
