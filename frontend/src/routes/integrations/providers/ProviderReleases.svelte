<script lang="ts">
import { Download, History, RotateCcw } from "@lucide/svelte";
import { Button, Chip, Disclosure, LoadingState, MetadataGrid, Notice, SectionHeading } from "@trakkin/svelte";
import { getAbortSignal, onDestroy, untrack } from "svelte";
import { getErrorMessage } from "#/lib/api/client.ts";
import {
  providerHistory,
  rollbackProvider,
  type ProviderHistoryResponse,
  type ProviderResponse,
  type ProviderSourceResponse,
  type RetainedProviderInstallationSnapshot as Installation,
} from "#/lib/api/generated/client.ts";
import { formatTimestamp, sentenceLabel } from "#/lib/presentation/format.ts";
import { providerReleaseWorkflow } from "#/routes/integrations/providers/provider-release-workflow.svelte.ts";
import ProviderReleaseReview from "#/routes/integrations/providers/ProviderReleaseReview.svelte";
import ProviderRollback from "#/routes/integrations/providers/ProviderRollback.svelte";
import ReleaseDigest from "#/routes/integrations/providers/ReleaseDigest.svelte";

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
let history = $state.raw<ProviderHistoryResponse>();
let historyError = $state("");
let retry = $state(0);
let replaceError = $state("");
let replacing = $state(false);
let limit = $state(5);
let selected = $state<{ installation: Installation; generation: string }>();
const past = $derived(
  history?.installations.filter((item) => !item.active && item.artifactId !== history?.artifactId) ?? [],
);

$effect(() => {
  const target = provider;
  const repository = source;
  replaceError = "";
  if (repository && !repository.revokedAt) {
    untrack(() => review.review(target.sourceId, target.providerId, target.version));
  }
  return review.close;
});

$effect(() => {
  void retry;
  const signal = getAbortSignal();
  history = undefined;
  historyError = "";
  void providerHistory(provider.providerId, { signal }).then(
    (result) => {
      if (!signal.aborted) history = result;
    },
    (error) => {
      if (!signal.aborted) historyError = getErrorMessage(error, "Provider history could not be loaded.");
    },
  );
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

async function restore(reason: string | null, report: (message: string) => void) {
  if (!selected || busy || pinned) return;
  const { installation, generation } = selected;
  if (!installation.compatible || !installation.verified || installation.active) return;
  const request = {
    retainedArtifactId: installation.artifactId,
    expectedGeneration: generation,
    recoveryReason: reason,
  };
  const restored = await onmutate((signal) => rollbackProvider(provider.providerId, request, { signal }), report);
  if (restored) selected = undefined;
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
          onclick={replace}
        >
          Replace provider
        </Button>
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
      <Notice tone="warning">
        {review.error}
        {#snippet actions()}<Button
            size="sm"
            onclick={() => void review.inspect()}
          >
            Retry inspection
          </Button>{/snippet}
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
  {#if pinned}<p class="text-meta text-text-muted">
      Unpin this release before replacing it or restoring a past version.
    </p>{/if}
</section>

{#if historyError}
  <Notice>
    {historyError}{#snippet actions()}<Button
        size="sm"
        onclick={() => retry++}
      >
        Retry history
      </Button>{/snippet}
  </Notice>
{:else if !history}
  <LoadingState
    inline
    label="Loading history&hellip;"
  />
{:else if past.length}
  <section
    aria-label="Past versions"
    class="min-w-0 space-y-2 pt-1"
  >
    <SectionHeading
      level={4}
      icon={History}
    >
      Past versions
    </SectionHeading>
    <ul
      aria-label="Retained provider installations"
      class="divide-y divide-border-subtle"
    >
      {#each past.slice(0, limit) as item (item.artifactId)}
        {const eligible = $derived(item.verified && item.compatible)}
        <li class="flex min-w-0 items-center justify-between gap-2 py-2 first:pt-0 last:pb-0">
          <div class="min-w-0 space-y-1">
            <div class="control-group flex-wrap text-meta text-text-muted">
              <span class="font-mono font-medium wrap-anywhere text-text-primary">v{item.version}</span>
              <span class="wrap-anywhere">{item.platform || "Unknown platform"}</span>
              {#if !eligible}<Chip
                  size="inline"
                  tone="warning"
                >
                  {item.verified ? "Incompatible" : "Unverified"}
                </Chip>{/if}
            </div>
            <code
              class="block truncate text-meta text-text-muted"
              title={item.indexDigest}
            >
              {item.indexDigest}
            </code>
          </div>
          {#if eligible}
            <Button
              size="sm"
              icon={RotateCcw}
              disabled={busy || pinned}
              aria-label={`Restore v${item.version} (${item.platform || "Unknown platform"})`}
              aria-haspopup="dialog"
              onclick={() => {
                if (history) selected = { installation: item, generation: history.generation };
              }}
            >
              Restore
            </Button>
          {/if}
        </li>
      {/each}
    </ul>
    {#if past.length > limit}<Button
        size="sm"
        variant="ghost"
        onclick={() => (limit += 10)}
      >
        Show older versions
      </Button>{/if}
  </section>
{/if}
{#if history?.activations.length}
  <Disclosure
    label="Activation history"
    class="border-t border-border-subtle pt-3"
  >
    <ol
      aria-label="Provider activation history"
      class="mt-2 divide-y divide-border-subtle text-meta text-text-muted"
    >
      {#each history.activations as activation (activation.generation)}
        <li class="space-y-1 py-2 wrap-anywhere last:pb-0">
          <p class="text-text-secondary">
            Generation {activation.generation} &middot; {sentenceLabel(activation.selectionKind)}
          </p>
          <code class="block">{activation.artifactId}</code>
          {#if activation.reason}<p>{activation.reason}</p>{/if}
        </li>
      {/each}
    </ol>
  </Disclosure>
{/if}
<ProviderRollback
  installation={selected?.installation}
  {busy}
  {pinned}
  onrestore={restore}
  onclose={() => (selected = undefined)}
/>
