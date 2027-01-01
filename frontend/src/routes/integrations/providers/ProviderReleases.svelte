<script lang="ts">
import Download from "@lucide/svelte/icons/download";
import History from "@lucide/svelte/icons/history";
import RotateCcw from "@lucide/svelte/icons/rotate-ccw";
import Tags from "@lucide/svelte/icons/tags";
import { AlertDialog, Button, Chip, LoadingState, MetadataGrid, Notice, SectionHeading } from "@trakkin/svelte";
import { formatTimestamp } from "@trakkin/svelte/format";
import { getAbortSignal, onDestroy, untrack } from "svelte";
import { getErrorMessage } from "#/lib/api/client.ts";
import {
  changeProviderRelease,
  providerHistory,
  type ProviderInstallationResponse,
  type ProviderResponse,
  type ProviderSourceResponse,
} from "#/lib/api/generated/client.ts";
import { providerReleaseWorkflow } from "#/routes/integrations/providers/provider-release-workflow.svelte.ts";
import ProviderReleaseReview from "#/routes/integrations/providers/ProviderReleaseReview.svelte";
import ReleaseDigest from "#/routes/integrations/providers/ReleaseDigest.svelte";

type Props = {
  provider: ProviderResponse;
  source?: ProviderSourceResponse;
  busy: boolean;
  onchoose: () => void;
  onmutate: (
    mutation: (signal: AbortSignal) => Promise<unknown>,
    onerror: (message: string) => void,
  ) => Promise<boolean>;
};

let { provider, source, busy, onchoose, onmutate }: Props = $props();

const lifetime = new AbortController();
const review = providerReleaseWorkflow(
  () => (source ? [source] : []),
  () => [provider],
  lifetime.signal,
);
let history = $state.raw<ProviderInstallationResponse[]>();
let historyError = $state("");
let revision = $state(0);
let limit = $state(5);
let replacing = $state(false);
let replaceError = $state("");
let switching = $state(false);
let switchError = $state("");
const pinned = $derived(provider.updatePolicy === "pinned");
const locked = $derived(busy || pinned || !source || !!source.revokedAt);
const previous = $derived(provider.previousRelease);
const changed = $derived(review.inspection && review.inspection.indexDigest !== provider.indexDigest);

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
  void revision;
  void loadHistory(provider.providerId, getAbortSignal());
});

onDestroy(() => lifetime.abort());

async function loadHistory(id: string, signal: AbortSignal) {
  history = undefined;
  historyError = "";
  try {
    const loaded = await providerHistory(id, { signal });
    if (!signal.aborted) history = loaded;
  } catch (cause) {
    if (!signal.aborted) historyError = getErrorMessage(cause, "Couldn't load the provider's history.");
  }
}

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

async function switchBack() {
  if (!previous || locked) return;
  const { version, indexDigest } = previous;
  switchError = "";
  const switched = await onmutate(
    (signal) => changeProviderRelease(provider.providerId, { version, indexDigest }, { signal }),
    (message) => (switchError = message),
  );
  if (switched) switching = false;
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
        {#snippet actions()}
          <Button
            size="sm"
            onclick={() => review.inspect()}
          >
            Retry inspection
          </Button>
        {/snippet}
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
  {#if pinned}<p class="text-meta text-text-muted">Unpin this release before changing its version.</p>{/if}
</section>

<section
  aria-label="Version history"
  class="min-w-0 space-y-2 pt-1"
>
  <SectionHeading
    level={4}
    icon={History}
  >
    Version history
  </SectionHeading>
  <div class="control-group flex-wrap">
    {#if previous}
      <Button
        size="sm"
        icon={RotateCcw}
        disabled={locked || !previous.compatible}
        title={previous.compatible
          ? "Use the copy saved on this server"
          : `This version of Trakkin can't run v${previous.version}`}
        aria-haspopup="dialog"
        onclick={() => {
          switchError = "";
          switching = true;
        }}
      >
        Switch back to saved v{previous.version}
      </Button>
    {/if}
    <Button
      size="sm"
      icon={Tags}
      disabled={locked}
      aria-haspopup="dialog"
      onclick={onchoose}
    >
      Choose another version
    </Button>
  </div>
  {#if historyError}
    <Notice>
      {historyError}
      {#snippet actions()}
        <Button
          size="sm"
          onclick={() => revision++}
        >
          Retry history
        </Button>
      {/snippet}
    </Notice>
  {:else if !history}
    <LoadingState
      inline
      label="Loading history&hellip;"
    />
  {:else}
    <ol
      aria-label="Installed versions"
      class="divide-y divide-border-subtle"
    >
      {#each history.slice(0, limit) as item, index (index)}
        <li class="min-w-0 space-y-1 py-2 text-meta text-text-muted last:pb-0">
          <div class="control-group flex-wrap">
            <span class="font-mono font-medium wrap-anywhere text-text-primary">v{item.version}</span>
            <span>{formatTimestamp(item.installedAt)}</span>
            <Chip size="inline">{item.automatic ? "Automatic" : "Manual"}</Chip>
          </div>
          <code
            class="block truncate"
            title={item.indexDigest}
          >
            {item.indexDigest}
          </code>
        </li>
      {/each}
    </ol>
    {#if history.length > limit}
      <Button
        size="sm"
        variant="ghost"
        onclick={() => (limit += 10)}
      >
        Show older versions
      </Button>
    {/if}
  {/if}
</section>
<AlertDialog.Root
  open={switching && !!previous}
  onOpenChange={(open) => {
    if (!open && !busy) switching = false;
  }}
>
  <AlertDialog.Confirm
    title={`Switch back to saved v${previous?.version}?`}
    confirmLabel="Switch version"
    variant="primary"
    {busy}
    error={switchError}
    onconfirm={switchBack}
  >
    Trakkin will use the copy saved on this server. Automatic updates turn off unless that copy is a newer version.
    Switching doesn't undo changes to your accounts.
  </AlertDialog.Confirm>
</AlertDialog.Root>
