<script lang="ts">
import type { ProviderSourceResponse } from "$/lib/api/generated/client";
import { formatTimestamp } from "$/lib/presentation/format";
import { ShieldCheck } from "@lucide/svelte";
import { MetadataGrid, Notice, SectionHeading } from "@trakkin/svelte";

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

<SectionHeading
  icon={ShieldCheck}
  level={4}>Source publisher</SectionHeading
>
{#if source.publisher}
  {@const publisher = source.publisher}
  <div class="min-w-0 space-y-1.5 text-meta wrap-anywhere text-text-secondary">
    <span class="text-text-muted">{publisher.method === "keyless" ? "Sigstore identity" : "Public key (PEM)"}</span>
    {#if publisher.method === "keyless"}
      <dl class="grid grid-cols-[auto_minmax(0,1fr)] gap-x-3 gap-y-1">
        <dt class="text-text-muted">Issuer</dt>
        <dd>{publisher.issuer}</dd>
        {#each publisher.identities as identity (identity)}
          <dt class="text-text-muted">Identity</dt>
          <dd>{identity}</dd>
        {/each}
      </dl>
    {:else}
      <pre class="code-block max-h-40">{publisher.pem}</pre>
    {/if}
  </div>
{:else}
  <p class="text-meta text-text-muted">Approve each release digest before installing.</p>
{/if}
