<script lang="ts">
import Server from "@lucide/svelte/icons/server";
import { joined } from "@trakkin/svelte/format";
import type { Activity } from "#/lib/api/generated/client.ts";

type Props = { event: Activity; detailed?: boolean };

let { event, detailed = false }: Props = $props();

let failed = $state<string>();
const icon = $derived(event.providerIcon);
const names = $derived([...new Set([event.connectionName, event.sourceName].filter(Boolean))]);
</script>

{#if names.length}
  <span
    class="inline-flex min-w-0 items-center gap-1.5 font-medium text-text-secondary"
    title={joined(...names)}
  >
    {#if icon && failed !== icon}
      <img
        class="size-3.5 shrink-0 rounded-xs object-contain"
        src={icon}
        alt=""
        loading="lazy"
        onerror={() => (failed = icon)}
      />
    {:else}
      <Server
        aria-hidden="true"
        size={13}
        class="shrink-0 text-text-muted"
      />
    {/if}
    <span class={detailed ? "wrap-anywhere" : "truncate"}>{detailed ? joined(...names) : names[0]}</span>
  </span>
{/if}
