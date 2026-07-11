<script lang="ts">
import type { HTMLInputAttributes } from "svelte/elements";

type Props = HTMLInputAttributes & {
  label: string;
};

let { label, value = $bindable(), ...attributes }: Props = $props();
</script>

<label class="grid gap-1">
  <span class="text-muted">{label}</span>
  <input
    {...attributes}
    bind:value
    class="h-8 rounded-md border border-line bg-canvas px-2 placeholder:text-muted/60"
  />
</label>
