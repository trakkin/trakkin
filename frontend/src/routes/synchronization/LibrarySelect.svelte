<script lang="ts">
import type { Library } from "$/lib/api";

export type Option = {
  label: string;
  library: Library;
};

type Props = {
  label: string;
  options: Option[];
  value: Library | undefined;
};

let { label, options, value = $bindable() }: Props = $props();
</script>

<label class="grid gap-1">
  <span class="text-muted">{label}</span>
  <select
    bind:value
    class="h-8 min-w-56 rounded-md border border-line bg-panel px-2"
  >
    {#each options as { label, library } (library)}
      <option value={library}>{label}</option>
    {/each}
  </select>
</label>
