<script lang="ts">
import RefreshCw from "@lucide/svelte/icons/refresh-cw";
import ShieldCheck from "@lucide/svelte/icons/shield-check";
import { Button, MetadataGrid, Notice, SectionHeading } from "@trakkin/svelte";
import type { ProviderSourceChecks, ProviderSourceResponse } from "#/lib/api/generated/client.ts";
import { formatTimestamp } from "#/lib/presentation/format.ts";
import SourceChecks from "#/routes/integrations/providers/SourceChecks.svelte";

type Props = {
  source: ProviderSourceResponse;
  installed: number;
  pending: boolean;
  onsave: (checks: ProviderSourceChecks, onerror: (message: string) => void) => Promise<boolean>;
};

let { source, installed, pending, onsave }: Props = $props();
let draft = $state<ProviderSourceChecks>();
let error = $state("");
let saved = $state(false);
const checks = $derived(draft ?? source.checks);
const dirty = $derived(
  checks.enabled !== source.checks.enabled || checks.intervalMinutes !== source.checks.intervalMinutes,
);

function edit(value?: ProviderSourceChecks) {
  draft = value;
  error = "";
  saved = false;
}

async function save(event: SubmitEvent) {
  event.preventDefault();
  if (pending || !dirty) return;
  error = "";
  saved = await onsave(checks, (message) => (error = message));
  if (saved) draft = undefined;
}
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
  icon={RefreshCw}
  level={4}
>
  Release checks
</SectionHeading>
<form
  class="space-y-2"
  onsubmit={save}
>
  <SourceChecks
    bind:checks={() => checks, edit}
    disabled={pending}
  />
  {#if source.revokedAt && checks.enabled}
    <p class="text-meta text-text-muted">Automatic checks will start when you trust this source.</p>
  {/if}
  {#if error}<Notice>{error}</Notice>
  {:else if saved && !dirty}<Notice tone="success">Update checks saved.</Notice>{/if}
  {#if dirty}
    <div class="flex justify-end gap-2">
      <Button
        size="sm"
        disabled={pending}
        onclick={() => edit()}
      >
        Cancel
      </Button>
      <Button
        type="submit"
        variant="primary"
        size="sm"
        loading={pending}
      >
        Save checks
      </Button>
    </div>
  {/if}
</form>

<SectionHeading
  icon={ShieldCheck}
  level={4}
>
  Source publisher
</SectionHeading>
{#if source.publisher}
  {const publisher = $derived(source.publisher)}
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
