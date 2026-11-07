<script lang="ts">
import type { Activity } from "$/lib/api/generated/client";
import { Server } from "@lucide/svelte";

type Props = { event: Activity; detailed?: boolean };

let { event, detailed = false }: Props = $props();
const names = $derived([...new Set([event.connectionName, event.sourceName].filter(Boolean))]);
</script>

{#if names.length}
  <span
    class="inline-flex min-w-0 items-center gap-1.5 font-medium text-text-secondary"
    title={names.join(" \u00b7 ")}
  >
    <Server
      aria-hidden="true"
      size={13}
      class="shrink-0 text-text-muted"
    />
    <span class={detailed ? "wrap-anywhere" : "truncate"}>{detailed ? names.join(" \u00b7 ") : names[0]}</span>
  </span>
{/if}
