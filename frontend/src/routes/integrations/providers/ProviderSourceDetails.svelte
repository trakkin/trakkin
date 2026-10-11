<script lang="ts">
import type { ProviderSourceResponse } from "$/lib/api/generated/client";
import { formatTimestamp } from "$/lib/presentation/format";
import { MetadataGrid, Notice } from "@trakkin/svelte";

type Props = {
  source: ProviderSourceResponse;
  installed: number;
};

let { source, installed }: Props = $props();
</script>

<MetadataGrid
  items={[
    ["Repository", source.repositoryUrl],
    ["Added", formatTimestamp(source.trustedAt)],
    ["Last check", formatTimestamp(source.lastCheckedAt, "Never")],
    [
      "Permission to run providers",
      source.revokedAt ? `Disabled since ${formatTimestamp(source.revokedAt)}` : "Enabled",
    ],
    ["Providers", `${source.availableProviders.length} discovered \u00b7 ${installed} installed`],
    ["Source ID", source.id, true],
  ]}
/>

{#if source.lastError}<Notice tone="warning">{source.lastError}</Notice>{/if}
