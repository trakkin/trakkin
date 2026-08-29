<script lang="ts">
import { Field } from "@trakkin/svelte";

export type Option = {
  label: string;
  source: string;
};

type Props = {
  label: string;
  options: Option[];
  value: string;
};

let { label, options, value = $bindable() }: Props = $props();
</script>

<Field {label}>
  <select
    bind:value
    class="h-(--control-height-md) min-w-56 rounded-control border border-border-strong bg-surface-panel px-2 text-text-primary"
  >
    {#each options as { label, source } (source)}
      <option value={source}>{label}</option>
    {/each}
  </select>
</Field>
