<script lang="ts">
import RefreshCw from "@lucide/svelte/icons/refresh-cw";
import ShieldCheck from "@lucide/svelte/icons/shield-check";
import { MetadataGrid, Notice, SectionHeading } from "@trakkin/svelte";
import { formatTimestamp } from "@trakkin/svelte/format";
import type { ProviderSource } from "#/lib/api/generated/client.ts";
import SectionSaveActions from "#/lib/components/SectionSaveActions.svelte";
import SourceChecks from "#/lib/components/SourceChecks.svelte";
import { type CheckSchedule, checkInterval, checkSchedule } from "#/lib/presentation/source-checks.ts";

type Props = {
  source: ProviderSource;
  installed: number;
  busy: boolean;
  onsave: (intervalMinutes: number | null, onerror: (message: string) => void) => Promise<boolean>;
};

let { source, installed, busy, onsave }: Props = $props();

let draft = $state<CheckSchedule>();
let error = $state("");
let saved = $state(false);

const checks = $derived(draft ?? checkSchedule(source));
const interval = $derived(checkInterval(checks));
const dirty = $derived(interval !== (source.intervalMinutes ?? null));

function edit(value?: CheckSchedule) {
  draft = value;
  error = "";
  saved = false;
}

async function save(event: SubmitEvent) {
  event.preventDefault();
  if (busy || !dirty || interval === undefined) return;
  error = "";
  saved = await onsave(interval, (message) => (error = message));
  if (saved) draft = undefined;
}
</script>

<MetadataGrid
  items={[
    ["Repository", source.repositoryUrl],
    ["Added", formatTimestamp(source.trustedAt)],
    ["Last check", formatTimestamp(source.lastCheckedAt, "Never")],
    ["Next check", formatTimestamp(source.nextCheckAt, "Not scheduled")],
    [
      "Permission to run providers",
      source.revokedAt ? `Disabled since ${formatTimestamp(source.revokedAt)}` : "Enabled",
    ],
    ["Providers", `${source.availableProviders.length} discovered \u00b7 ${installed} installed`],
    ["Source ID", source.id, true],
  ]}
/>

{#if source.lastError}<Notice tone="warning">{source.lastError}</Notice>{/if}

<form
  class="space-y-2"
  onsubmit={save}
>
  <SectionHeading
    icon={RefreshCw}
    level={4}
    class="min-h-7"
  >
    Release checks
    {#snippet actions()}
      <SectionSaveActions
        label="checks"
        {dirty}
        {saved}
        {busy}
        oncancel={() => edit()}
      />
    {/snippet}
  </SectionHeading>
  <SourceChecks
    bind:checks={() => checks, edit}
    disabled={busy}
  />
  {#if source.revokedAt && checks.automatic}
    <p class="text-meta text-text-muted">Automatic checks will start when you trust this source.</p>
  {/if}
  {#if error}<Notice>{error}</Notice>{/if}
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
    <p class="text-text-muted">{publisher.method === "keyless" ? "Sigstore identity" : "Public key (PEM)"}</p>
    {#if publisher.method === "keyless"}
      <MetadataGrid
        items={[
          ["Issuer", publisher.issuer],
          ...publisher.identities.map((identity) => ["Identity", identity] as const),
        ]}
      />
    {:else}
      <pre class="code-block max-h-40">{publisher.pem}</pre>
    {/if}
  </div>
{:else}
  <p class="text-meta text-text-muted">Approve each release digest before installing.</p>
{/if}
