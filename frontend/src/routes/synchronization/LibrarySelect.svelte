<script lang="ts">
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

<label class="grid gap-1">
  <span class="text-muted">{label}</span>
  <select
    bind:value
    class="h-8 min-w-56 rounded-md border border-line bg-panel px-2"
  >
    {#each options as { label, source } (source)}
      <option value={source}>{label}</option>
    {/each}
  </select>
</label>
