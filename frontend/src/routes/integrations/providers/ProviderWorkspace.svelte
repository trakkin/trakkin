<script lang="ts">
import { getErrorMessage } from "$/lib/api/client";
import {
  changeProviderSourceTrust,
  listProviderSources,
  listProviders,
  type ProviderResponse as Provider,
  type ProviderSourceResponse as ProviderSource,
  type TrustProviderSourceRequest,
  refreshProviderSource,
  removeProviderSource,
  trustProviderSource,
} from "$/lib/api/generated/client";
import { latestRequest } from "$/lib/api/latest-request";
import DirectoryRow from "$/lib/components/DirectoryRow.svelte";
import { formatTimestamp } from "$/lib/presentation/format";
import { publishedId, providerName, sourceLabel } from "$/lib/presentation/providers";
import ProviderSourceDetails from "$/routes/integrations/providers/ProviderSourceDetails.svelte";
import ProviderSourceForm from "$/routes/integrations/providers/ProviderSourceForm.svelte";
import { goto } from "$app/navigation";
import { resolve } from "$app/paths";
import { page } from "$app/state";
import { PackageOpen, Plug, Plus, ShieldCheck, Trash, X } from "@lucide/svelte";
import {
  AlertDialog,
  Button,
  Chip,
  EmptyState,
  IconButton,
  LoadingState,
  MetadataGrid,
  Notice,
  PageToolbar,
  RefreshButton,
  Switch,
  UnavailableState,
} from "@trakkin/svelte";
import { onDestroy, onMount, tick } from "svelte";

type Props = { view?: "providers" | "sources"; onLoadingChange?: (loading: boolean) => void };

let { view = "providers", onLoadingChange }: Props = $props();
let sources = $state<ProviderSource[]>([]);
let providers = $state<Provider[]>([]);
let pending = $state<Record<string, boolean>>({});
let loading = $state(true);
let loaded = $state(false);
let errorMessage = $state("");
const showSourceForm = $derived(view === "sources" && page.url.searchParams.get("add") === "1");
let sourceConfirmation = $state<ProviderSource>();
let removeOpen = $state(false);
let pendingRemoval = $state<ProviderSource>();
let removalErrorMessage = $state("");
const loads = latestRequest();
const lifecycleController = new AbortController();

const installedIds = $derived(new Set(providers.map(({ providerId }) => providerId)));
const sourcesById = $derived(new Map(sources.map((source) => [source.id, source])));
let availableProviders = $derived(
  sources
    .flatMap((source) =>
      source.availableProviders
        .filter((available) => !installedIds.has(available.providerId))
        .map((available) => ({
          source,
          providerId: available.providerId,
          name: publishedId(available.providerId),
          versions: available.versions,
        })),
    )
    .sort((left, right) => left.name.localeCompare(right.name)),
);

$effect(() => onLoadingChange?.(loading));
export async function refresh() {
  await loadProviders();
}
onMount(() => {
  void loadProviders();
});

onDestroy(() => lifecycleController.abort());

async function loadProviders() {
  const signal = loads.start(lifecycleController.signal);
  loading = true;
  errorMessage = "";
  try {
    const [nextSources, nextProviders] = await Promise.all([
      listProviderSources({ signal }),
      listProviders({ signal }),
    ]);
    if (signal.aborted) return;
    sources = nextSources;
    providers = nextProviders;
    loaded = true;
  } catch (error) {
    if (!signal.aborted && !(error instanceof Error && error.name === "AbortError"))
      errorMessage = getErrorMessage(error, "Providers could not be loaded");
  } finally {
    if (!signal.aborted) loading = false;
  }
}

function toggleSourceForm() {
  if (showSourceForm) void closeSourceForm();
  else void goto(resolve("/integrations/sources?add=1"), { keepFocus: true, noScroll: true });
}

async function closeSourceForm() {
  await goto(resolve("/integrations/sources"), { replaceState: true, keepFocus: true, noScroll: true });
  await tick();
  document.getElementById("integration-add-source")?.focus();
}

function connectProvider(providerId: string) {
  void goto(resolve(`/integrations/connections?create=1&provider=${encodeURIComponent(providerId)}`));
}

function addSource(input: TrustProviderSourceRequest) {
  return runMutation("source:add", async (signal) => {
    const confirmed = await trustProviderSource(input, { signal });
    if (signal.aborted) return;
    sourceConfirmation = confirmed;
    if (showSourceForm) await closeSourceForm();
  });
}

async function refreshSource(source: ProviderSource) {
  await runMutation(`source:${source.id}`, (signal) => refreshProviderSource(source.id, { signal }));
}

async function changeSourceTrust(source: ProviderSource, trusted: boolean) {
  await runMutation(`source:${source.id}`, (signal) => changeProviderSourceTrust(source.id, { trusted }, { signal }));
}

function requestSourceRemoval(source: ProviderSource) {
  removalErrorMessage = "";
  pendingRemoval = source;
  removeOpen = true;
}

async function confirmRemoval() {
  const source = pendingRemoval;
  if (!source) return;
  const succeeded = await runMutation(
    `source:${source.id}:remove`,
    (signal) => removeProviderSource(source.id, { signal }),
    (message) => (removalErrorMessage = message),
  );
  if (succeeded) {
    removeOpen = false;
    pendingRemoval = undefined;
  }
}

function changeRemoveOpen(open: boolean) {
  removeOpen = open;
  if (!open && !removalPending()) {
    pendingRemoval = undefined;
    removalErrorMessage = "";
  }
}

function removalPending(): boolean {
  return Boolean(pendingRemoval && pending[`source:${pendingRemoval.id}:remove`]);
}

async function runMutation(
  key: string,
  mutation: (signal: AbortSignal) => Promise<unknown>,
  onError?: (message: string) => void,
): Promise<boolean> {
  const signal = lifecycleController.signal;
  if (signal.aborted || pending[key]) return false;
  pending = { ...pending, [key]: true };
  errorMessage = "";
  try {
    await mutation(signal);
    if (signal.aborted) return false;
    await loadProviders();
    return !signal.aborted;
  } catch (error) {
    if (signal.aborted || (error instanceof Error && error.name === "AbortError")) return false;
    const message = getErrorMessage(error, "Provider operation failed");
    await loadProviders();
    if (signal.aborted) return false;
    if (onError) onError(message);
    else errorMessage = message;
    return false;
  } finally {
    if (!signal.aborted) pending = { ...pending, [key]: false };
  }
}

function removalDescription(): string {
  if (!pendingRemoval) return "";
  const { id, repositoryUrl } = pendingRemoval;
  return providers.some((provider) => provider.sourceId === id)
    ? `${repositoryUrl} still has installed providers and can't be removed.`
    : `Trakkin will stop checking ${repositoryUrl} for releases.`;
}
</script>

<div class="flex h-full min-h-0 flex-col">
  <PageToolbar label="Provider actions">
    <Button
      id="integration-add-source"
      class="ml-auto flex w-fit"
      icon={showSourceForm ? X : Plus}
      onclick={toggleSourceForm}
      aria-expanded={view === "sources" && showSourceForm}
      aria-controls="provider-source-form">{showSourceForm ? "Close" : "Add source"}</Button
    >
  </PageToolbar>
  <div class="min-h-0 flex-1 overflow-y-auto">
    <div class="flex w-full flex-col">
      {#if !loaded && errorMessage}
        <UnavailableState
          title="Providers unavailable"
          message={errorMessage}
          retry={loadProviders}
        />
      {:else if errorMessage}
        <Notice
          banner
          dismiss={{ label: "Dismiss error", onclick: () => (errorMessage = "") }}>{errorMessage}</Notice
        >
      {/if}

      {#if sourceConfirmation}
        <Notice
          tone="success"
          banner
          dismiss={{ label: "Dismiss source confirmation", onclick: () => (sourceConfirmation = undefined) }}
        >
          <p class="text-label font-[560] text-text-primary">
            {sourceConfirmation.revokedAt ? "Repository added for browsing" : "Repository trusted"}
          </p>
          <p class="break-all font-mono text-meta text-text-muted">{sourceConfirmation.repositoryUrl}</p>
        </Notice>
      {/if}

      <div hidden={view !== "sources" || (!loaded && !!errorMessage)}>
        <section
          aria-labelledby="trusted-sources-heading"
          class="min-w-0"
        >
          <h2
            class="sr-only"
            id="trusted-sources-heading"
          >
            Provider sources
          </h2>
          <ProviderSourceForm
            open={showSourceForm}
            pending={Boolean(pending["source:add"])}
            oncancel={toggleSourceForm}
            onerror={(message) => (errorMessage = message)}
            onsave={addSource}
          />
          {#if loading && !sources.length}
            <LoadingState label="Loading sources&hellip;" />
          {:else if !sources.length && !showSourceForm}
            <EmptyState
              icon={ShieldCheck}
              title="No provider sources"
              description="Add a repository to browse its providers. You can decide whether to trust it later."
            >
              {#snippet actions()}
                <Button
                  onclick={toggleSourceForm}
                  size="sm"
                  variant="secondary"><Plus size={14} />Add source</Button
                >
              {/snippet}
            </EmptyState>
          {:else}
            <ul
              aria-label="Provider sources"
              class="divide-y divide-border-subtle"
            >
              {#each sources as source (source.id)}
                <DirectoryRow
                  name={source.repositoryUrl}
                  icon={ShieldCheck}
                  status={source.revokedAt
                    ? { label: "Trust revoked", tone: "neutral" }
                    : source.lastError
                      ? { label: "Source issue", tone: "warning" }
                      : { label: "Trusted", tone: "success" }}
                >
                  {#snippet metadata()}
                    {#if source.lastError}
                      <span
                        class="line-clamp-2 wrap-anywhere text-warning"
                        title={source.lastError}
                        role="alert">{source.lastError}</span
                      >
                    {:else}
                      <span
                        >{source.availableProviders.length}
                        {source.availableProviders.length === 1 ? "provider" : "providers"}</span
                      >
                    {/if}
                  {/snippet}
                  {#snippet actions()}
                    <Switch
                      aria-label={`Allow providers from ${source.repositoryUrl} to run`}
                      bind:checked={
                        () => !source.revokedAt, (checked) => void changeSourceTrust(source, Boolean(checked))
                      }
                      disabled={Boolean(pending[`source:${source.id}`]) ||
                        Boolean(pending[`source:${source.id}:remove`])}
                    />
                    <RefreshButton
                      size="sm"
                      busy={!!pending[`source:${source.id}`]}
                      disabled={!!pending[`source:${source.id}:remove`]}
                      label={`Refresh ${source.repositoryUrl}`}
                      onclick={() => refreshSource(source)}
                    />
                    <IconButton
                      disabled={Boolean(pending[`source:${source.id}:remove`]) ||
                        Boolean(pending[`source:${source.id}`])}
                      size="sm"
                      label={`Remove source ${source.repositoryUrl}`}
                      onclick={() => requestSourceRemoval(source)}
                      title="Remove source"
                      variant="danger"
                      icon={Trash}
                    />
                  {/snippet}
                  {#snippet details()}
                    <ProviderSourceDetails
                      {source}
                      installed={providers.filter((provider) => provider.sourceId === source.id).length}
                    />
                  {/snippet}
                </DirectoryRow>
              {/each}
            </ul>
          {/if}
        </section>
      </div>

      <div hidden={view !== "providers" || (!loaded && !!errorMessage)}>
        <section
          aria-labelledby="provider-directory-heading"
          class="min-w-0"
        >
          <h2
            class="sr-only"
            id="provider-directory-heading"
          >
            Provider directory
          </h2>

          {#if loading && providers.length === 0 && availableProviders.length === 0}
            <LoadingState label="Loading providers&hellip;" />
          {:else if providers.length === 0 && availableProviders.length === 0}
            <EmptyState
              icon={PackageOpen}
              title="No providers available"
              description="Add a source that lists a provider for your service."
            >
              {#snippet actions()}
                <Button
                  onclick={toggleSourceForm}
                  size="sm"
                  variant="secondary"
                >
                  <ShieldCheck
                    aria-hidden="true"
                    size={14}
                  />
                  Add source
                </Button>
              {/snippet}
            </EmptyState>
          {:else}
            <ul
              aria-label={sources.length === 1 ? `Providers from ${sources[0].repositoryUrl}` : "Provider directory"}
              class="divide-y divide-border-subtle"
            >
              {#each providers as provider (provider.providerId)}
                {@const name = providerName(provider)}
                {@const source = sourcesById.get(provider.sourceId)}
                <DirectoryRow
                  {name}
                  title={provider.providerId}
                  icon={Plug}
                  status={{ label: "Installed", tone: "success" }}
                >
                  {#snippet metadata()}
                    <span class="shrink-0 font-mono">v{provider.version}</span><span aria-hidden="true">&middot;</span>
                    <span
                      class="truncate"
                      title={sourceLabel(source)}>{sourceLabel(source)}</span
                    >
                  {/snippet}
                  {#snippet actions()}
                    <IconButton
                      label={`Connect ${name}`}
                      title="Create connection"
                      size="sm"
                      disabled={!source || !!source.revokedAt}
                      onclick={() => connectProvider(provider.providerId)}
                      icon={Plug}
                    />
                  {/snippet}
                  {#snippet details()}
                    {#if provider.description}<p class="text-label wrap-anywhere text-text-secondary">
                        {provider.description}
                      </p>{/if}
                    <MetadataGrid
                      items={[
                        ["Provider ID", provider.providerId, true],
                        ["Installed", formatTimestamp(provider.installedAt)],
                        ["Platform", provider.platform, true],
                        ["Digest", provider.indexDigest, true],
                      ]}
                    />
                  {/snippet}
                </DirectoryRow>
              {/each}
              {#each availableProviders as entry (`${entry.source.id}:${entry.providerId}`)}
                <DirectoryRow
                  inline
                  name={entry.name}
                  title={entry.providerId}
                  icon={PackageOpen}
                  status={{ label: "Available", tone: "info" }}
                >
                  {#snippet metadata()}
                    <span class="shrink-0 font-mono">v{entry.versions[0] ?? "Unknown"}</span><span aria-hidden="true"
                      >&middot;</span
                    >
                    <span
                      class="truncate"
                      title={entry.source.repositoryUrl}>{sourceLabel(entry.source)}</span
                    >
                  {/snippet}
                  {#snippet details()}
                    <MetadataGrid
                      items={[
                        ["Provider ID", entry.providerId, true],
                        ["Source", entry.source.repositoryUrl],
                      ]}
                    />
                    <div class="control-group flex-wrap">
                      <h4 class="mr-1 text-label font-medium">Available versions</h4>
                      {#each entry.versions as version (version)}
                        <Chip size="inline">v{version}</Chip>
                      {:else}
                        <span class="text-meta text-text-muted">No releases listed.</span>
                      {/each}
                    </div>
                  {/snippet}
                </DirectoryRow>
              {/each}
            </ul>
          {/if}
        </section>
      </div>
    </div>
  </div>

  <AlertDialog.Root
    onOpenChange={changeRemoveOpen}
    bind:open={removeOpen}
  >
    <AlertDialog.Confirm
      title="Remove provider source?"
      confirmLabel="Remove"
      busy={removalPending()}
      error={removalErrorMessage}
      onconfirm={confirmRemoval}
    >
      {removalDescription()}
    </AlertDialog.Confirm>
  </AlertDialog.Root>
</div>
