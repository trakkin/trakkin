<script lang="ts">
import type { ConnectionDirectoryResponse } from "$/lib/api/generated/client";
import { resolve } from "$app/paths";
import { Panel, SectionHeading } from "@trakkin/svelte";

type Props = {
  connection: ConnectionDirectoryResponse;
};

let { connection }: Props = $props();

const sources = $derived(connection.sources.filter(({ availability }) => availability !== "removed"));
</script>

<SectionHeading class="mb-2">{connection.displayName}</SectionHeading>
<Panel>
  <ul class="divide-y divide-border-subtle">
    {#each sources as { id, displayName } (id)}
      <li>
        <a
          href={resolve("/catalog/[source]", { source: id })}
          class="block px-4 py-3 hover:text-accent">{displayName}</a
        >
      </li>
    {:else}
      <li class="px-4 py-3 text-text-muted">This account has no libraries.</li>
    {/each}
  </ul>
</Panel>
