<script lang="ts">
import { CopyButton } from "@trakkin/svelte";

type Props = { label: string; value: string; note?: string };

let { label, value, note }: Props = $props();
</script>

<div
  class="grid min-w-0 grid-cols-[minmax(0,1fr)_auto] items-center gap-x-2 gap-y-0.5 px-3 py-2 text-meta text-text-muted @lg:py-2.5"
>
  <p class="font-medium">{label}</p>
  <div class="col-start-2 row-start-1 @lg:row-span-2">
    <CopyButton
      {value}
      label={`Copy ${label.toLowerCase()}`}
    />
  </div>
  <code class="col-span-full font-mono break-all text-text-secondary @lg:col-span-1">{value}</code>
  {#if note}<p class="col-span-full wrap-anywhere">{note}</p>{/if}
</div>
