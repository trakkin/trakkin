<script lang="ts">
import { Server } from "@lucide/svelte";
import type { Activity } from "#/lib/api/generated/client.ts";
import { activityConnectionIcon } from "#/lib/presentation/activity.ts";

type Props = { event: Activity; detailed?: boolean };

let { event, detailed = false }: Props = $props();
const icon = $derived(activityConnectionIcon(event));
const names = $derived([...new Set([event.connectionName, event.sourceName].filter(Boolean))]);
let failed = $state<string>();
</script>

{#if names.length}
  <span
    class="inline-flex min-w-0 items-center gap-1.5 font-medium text-text-secondary"
    title={names.join(" \u00b7 ")}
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
    <span class={detailed ? "wrap-anywhere" : "truncate"}>{detailed ? names.join(" \u00b7 ") : names[0]}</span>
  </span>
{/if}
