<script lang="ts">
import type { ProviderResponse, ProviderSourceResponse } from "$/lib/api/generated/client";
import { formatTimestamp } from "$/lib/presentation/format";
import { providerReleaseWorkflow } from "$/routes/integrations/providers/provider-release-workflow.svelte";
import ProviderReleaseReview from "$/routes/integrations/providers/ProviderReleaseReview.svelte";
import ReleaseDigest from "$/routes/integrations/providers/ReleaseDigest.svelte";
import { Download } from "@lucide/svelte";
import { Button, Chip, LoadingState, MetadataGrid, Notice } from "@trakkin/svelte";
import { onDestroy, untrack } from "svelte";

type Props = {
  provider: ProviderResponse;
  source?: ProviderSourceResponse;
  busy: boolean;
  onmutate: (
    mutation: (signal: AbortSignal) => Promise<unknown>,
    onerror: (message: string) => void,
  ) => Promise<boolean>;
};

let { provider, source, busy, onmutate }: Props = $props();

const lifetime = new AbortController();
onDestroy(() => lifetime.abort());
const review = providerReleaseWorkflow(
  () => (source ? [source] : []),
  () => [provider],
  lifetime.signal,
);
const pinned = $derived(provider.updatePolicy === "pinned");
const changed = $derived(review.inspection && review.inspection.indexDigest !== provider.indexDigest);
let replaceError = $state("");
let replacing = $state(false);

$effect(() => {
  const target = provider;
  const repository = source;
  replaceError = "";
  if (repository && !repository.revokedAt) {
    untrack(() => review.review(target.sourceId, target.providerId, target.version));
  }
  return review.close;
});

async function replace() {
  const mutation = review.reviewedMutation();
  if (busy || !changed || !mutation) return;
  replacing = true;
  replaceError = "";
  try {
    await onmutate(mutation, (message) => (replaceError = message));
  } finally {
    replacing = false;
  }
}
</script>

<section
  aria-label="Current release"
  class="@container min-w-0 space-y-3"
>
  {#if review.loading}
    <LoadingState
      inline
      label="Inspecting current release&hellip;"
    />
  {:else if review.inspection}
    <ProviderReleaseReview
      current
      inspection={review.inspection}
      installed={provider}
    />
    {#if changed}
      <div class="flex justify-end">
        <Button
          size="sm"
          icon={Download}
          variant="primary"
          loading={replacing}
          disabled={busy || review.disabled}
          onclick={replace}>Replace provider</Button
        >
      </div>
    {/if}
  {:else}
    <div class="control-group flex-wrap text-label">
      <h4 class="font-semibold">Current release</h4>
      <Chip size="inline">v{provider.version}</Chip>
    </div>
    {#if provider.description}<p class="text-label wrap-anywhere text-text-secondary">{provider.description}</p>{/if}
    <MetadataGrid
      items={[
        ["Installed", formatTimestamp(provider.installedAt)],
        ["Platform", provider.platform, true],
        ["Publisher", provider.publisher ?? "Digest approved manually"],
      ]}
    />
    <div class="rounded-panel border border-border-subtle">
      <ReleaseDigest
        label="Installed digest"
        value={provider.indexDigest}
      />
    </div>
    {#if review.error}
      <Notice tone="warning"
        >{review.error}
        {#snippet actions()}<Button
            size="sm"
            onclick={() => void review.inspect()}>Retry inspection</Button
          >{/snippet}
      </Notice>
    {:else}
      <p class="text-meta text-text-muted">
        {source?.revokedAt
          ? "Source trust revoked. These details are from the installed copy."
          : "The source no longer lists this version."}
      </p>
    {/if}
  {/if}
  {#if replaceError}<Notice>{replaceError}</Notice>{/if}
  {#if pinned}<p class="text-meta text-text-muted">Unpin this release before replacing it.</p>{/if}
</section>
