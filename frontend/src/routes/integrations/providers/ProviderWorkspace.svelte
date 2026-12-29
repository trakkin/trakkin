<script lang="ts">
import { goto } from "$app/navigation";
import { resolve } from "$app/paths";
import { page } from "$app/state";
import PackageOpen from "@lucide/svelte/icons/package-open";
import PackagePlus from "@lucide/svelte/icons/package-plus";
import Plug from "@lucide/svelte/icons/plug";
import Plus from "@lucide/svelte/icons/plus";
import ShieldCheck from "@lucide/svelte/icons/shield-check";
import Trash from "@lucide/svelte/icons/trash";
import X from "@lucide/svelte/icons/x";
import {
  AlertDialog,
  Button,
  EmptyState,
  IconButton,
  LoadingState,
  MetadataGrid,
  NoResults,
  Notice,
  RefreshButton,
  SearchToolbar,
  Select,
  Switch,
  UnavailableState,
} from "@trakkin/svelte";
import { onDestroy, onMount, tick } from "svelte";
import { getErrorMessage } from "#/lib/api/client.ts";
import {
  changeProviderSourceChecks,
  changeProviderSourceTrust,
  changeProviderUpdatePolicy,
  listProviderSources,
  listProviders,
  type ProviderResponse as Provider,
  type ProviderSourceResponse as ProviderSource,
  type TrustProviderSourceRequest,
  refreshProviderSource,
  removeProvider,
  removeProviderSource,
  trustProviderSource,
} from "#/lib/api/generated/client.ts";
import { latestRequest } from "#/lib/api/latest-request.ts";
import DirectoryRow from "#/lib/components/DirectoryRow.svelte";
import { iconImages } from "#/lib/presentation/artwork.ts";
import { formatInterval } from "#/lib/presentation/format.ts";
import { publishedId, providerName, sourceLabel } from "#/lib/presentation/providers.ts";
import { providerReleaseWorkflow } from "#/routes/integrations/providers/provider-release-workflow.svelte.ts";
import ProviderActions from "#/routes/integrations/providers/ProviderActions.svelte";
import ProviderReleaseDrawer from "#/routes/integrations/providers/ProviderReleaseDrawer.svelte";
import ProviderReleases from "#/routes/integrations/providers/ProviderReleases.svelte";
import ProviderSourceDetails from "#/routes/integrations/providers/ProviderSourceDetails.svelte";
import ProviderSourceForm from "#/routes/integrations/providers/ProviderSourceForm.svelte";

type Props = { view?: "providers" | "sources"; onLoadingChange?: (loading: boolean) => void };

type RemovalTarget = { kind: "provider"; provider: Provider } | { kind: "source"; source: ProviderSource };

let { view = "providers", onLoadingChange }: Props = $props();
let sources = $state<ProviderSource[]>([]);
let providers = $state<Provider[]>([]);
let pending = $state<Record<string, boolean>>({});
let loading = $state(true);
let loaded = $state(false);
let errorMessage = $state("");
const showSourceForm = $derived(view === "sources" && page.url.searchParams.get("add") === "1");
let installedProvider = $state<Provider>();
let search = $state("");
let sourceSearch = $state("");
let sourceStatusFilter = $state("all");
const sourceStatusItems = [
  { value: "all", label: "All sources" },
  { value: "trusted", label: "Trusted" },
  { value: "revoked", label: "Trust revoked" },
  { value: "issues", label: "Needs attention" },
];
let statusFilter = $state("all");
const statusItems = [
  { value: "all", label: "All providers" },
  { value: "installed", label: "Installed" },
  { value: "available", label: "Available" },
  { value: "updates", label: "Updates available" },
];
let sourceConfirmation = $state<ProviderSource>();
let removeOpen = $state(false);
let pendingRemoval = $state<RemovalTarget>();
let removalErrorMessage = $state("");
const loads = latestRequest();
const lifecycleController = new AbortController();

const release = providerReleaseWorkflow(
  () => sources,
  () => providers,
  lifecycleController.signal,
);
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

const needle = $derived(search.trim().toLocaleLowerCase());
const sourceNeedle = $derived(sourceSearch.trim().toLocaleLowerCase());
const visibleSources = $derived(
  sources.filter(
    (source) =>
      (sourceStatusFilter === "all" ||
        (sourceStatusFilter === "trusted" && !source.revokedAt) ||
        (sourceStatusFilter === "revoked" && Boolean(source.revokedAt)) ||
        (sourceStatusFilter === "issues" && Boolean(source.lastError))) &&
      `${source.repositoryUrl} ${source.availableProviders.map((provider) => provider.providerId).join(" ")}`
        .toLocaleLowerCase()
        .includes(sourceNeedle),
  ),
);
$effect(() => onLoadingChange?.(loading));
export async function refresh() {
  await loadProviders();
}
const visibleProviders = $derived(
  providers.filter(
    (provider) =>
      statusFilter !== "available" &&
      (statusFilter !== "updates" || provider.availableUpdate) &&
      `${provider.name ?? ""} ${provider.providerId} ${sourceLabel(sourcesById.get(provider.sourceId))}`
        .toLocaleLowerCase()
        .includes(needle),
  ),
);
const visibleAvailableProviders = $derived(
  availableProviders.filter(
    (entry) =>
      (statusFilter === "all" || statusFilter === "available") &&
      `${entry.name} ${entry.providerId} ${sourceLabel(entry.source)}`.toLocaleLowerCase().includes(needle),
  ),
);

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
    release.synchronize();
  } catch (error) {
    if (!signal.aborted && !(error instanceof Error && error.name === "AbortError"))
      errorMessage = getErrorMessage(error, "Providers could not be loaded");
  } finally {
    if (!signal.aborted) loading = false;
  }
}

function toggleSourceForm() {
  if (showSourceForm) void closeSourceForm();
  else {
    release.close();
    void goto(resolve("integrations/sources?add=1"), { reset: false });
  }
}

async function closeSourceForm() {
  await goto(resolve("integrations/sources"), { replace: true, reset: false });
  await tick();
  document.getElementById("integration-add-source")?.focus();
}

function connectProvider(providerId: string) {
  void goto(resolve(`integrations/connections?create=1&provider=${encodeURIComponent(providerId)}`));
}

function addSource(input: TrustProviderSourceRequest) {
  return runMutation("source:add", async (signal) => {
    const confirmed = await trustProviderSource(input, { signal });
    if (signal.aborted) return;
    sourceConfirmation = confirmed;
    if (showSourceForm) await closeSourceForm();
  });
}

async function installSelectedProvider(report: (message: string) => void) {
  const mutate = release.reviewedMutation();
  if (!mutate) return;
  const reviewed = release.inspection;
  await runMutation(
    release.pendingKey,
    async (signal) => {
      const added = await mutate(signal);
      if (added && !signal.aborted) installedProvider = added;
    },
    (message) => {
      if (reviewed === release.inspection) report(message);
      else errorMessage = message;
    },
  );
}

async function refreshSource(source: ProviderSource) {
  await runMutation(`source:${source.id}`, (signal) => refreshProviderSource(source.id, { signal }));
}

async function changeSourceTrust(source: ProviderSource, trusted: boolean) {
  await runMutation(`source:${source.id}`, (signal) => changeProviderSourceTrust(source.id, { trusted }, { signal }));
}

function requestProviderUpdate(provider: Provider) {
  const update = provider.availableUpdate;
  if (!update || provider.updatePolicy === "pinned") return;
  release.review(provider.sourceId, provider.providerId, update.version);
  if (!release.open) errorMessage = "The update is no longer listed. Refresh the provider source and try again.";
}

function chooseProviderVersion(provider: Provider) {
  const versions = sourcesById
    .get(provider.sourceId)
    ?.availableProviders.find((available) => available.providerId === provider.providerId)?.versions;
  release.review(provider.sourceId, provider.providerId, versions?.includes(provider.version) ? provider.version : "");
  if (!release.open) errorMessage = "The source doesn't list any versions. Refresh it and try again.";
}

async function changePolicy(provider: Provider, updatePolicy: Provider["updatePolicy"]) {
  if (updatePolicy === provider.updatePolicy) return;
  await runMutation(`provider:${provider.providerId}`, (signal) =>
    changeProviderUpdatePolicy(provider.providerId, { updatePolicy }, { signal }),
  );
}

function requestProviderRemoval(provider: Provider) {
  removalErrorMessage = "";
  pendingRemoval = { kind: "provider", provider };
  removeOpen = true;
}

function requestSourceRemoval(source: ProviderSource) {
  removalErrorMessage = "";
  pendingRemoval = { kind: "source", source };
  removeOpen = true;
}

async function confirmRemoval() {
  const target = pendingRemoval;
  if (!target) return;
  const key = removalKey(target);
  const succeeded = await runMutation(
    key,
    (signal) =>
      target.kind === "provider"
        ? removeProvider(target.provider.providerId, { signal })
        : removeProviderSource(target.source.id, { signal }),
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

function removalKey(target: RemovalTarget): string {
  return target.kind === "provider" ? `provider:${target.provider.providerId}` : `source:${target.source.id}:remove`;
}

function removalPending(): boolean {
  return Boolean(pendingRemoval && pending[removalKey(pendingRemoval)]);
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

function sourceSchedule(source: ProviderSource) {
  if (!source.checks.enabled) return "Manual checks";
  if (source.revokedAt) return "Checks paused";
  return `Checks every ${formatInterval(source.checks.intervalMinutes)}`;
}

function removalTitle(): string {
  return pendingRemoval?.kind === "source" ? "Remove provider source?" : "Remove provider?";
}

function removalDescription(): string {
  if (!pendingRemoval) return "";
  if (pendingRemoval.kind === "source") {
    const { id, repositoryUrl } = pendingRemoval.source;
    return providers.some((provider) => provider.sourceId === id)
      ? `Uninstall the providers from ${repositoryUrl} before removing this source.`
      : `Trakkin will stop checking ${repositoryUrl} for releases.`;
  }
  const name = providerName(pendingRemoval.provider);
  return `This uninstalls ${name} for everyone on this server.`;
}
</script>

<div class="flex h-full min-h-0 flex-col">
  <SearchToolbar
    label={view === "sources" ? "Source filters" : "Provider filters"}
    searchLabel={view === "sources" ? "Search sources" : "Search providers"}
    bind:value={
      () => (view === "sources" ? sourceSearch : search),
      (value) => {
        if (view === "sources") sourceSearch = value;
        else search = value;
      }
    }
  >
    {#snippet filters()}{#if view === "providers"}
        <Select
          ariaLabel="Provider status"
          items={statusItems}
          bind:value={statusFilter}
          class="min-w-0 flex-1 sm:w-40 sm:flex-none"
        />
      {:else}<Select
          ariaLabel="Source status"
          items={sourceStatusItems}
          bind:value={sourceStatusFilter}
          class="min-w-0 flex-1 sm:w-40 sm:flex-none"
        />{/if}{/snippet}
    {#snippet actions()}<Button
        id="integration-add-source"
        icon={showSourceForm ? X : Plus}
        onclick={toggleSourceForm}
        aria-expanded={view === "sources" && showSourceForm}
        aria-controls="provider-source-form"
      >
        {showSourceForm ? "Close" : "Add source"}
      </Button>{/snippet}
  </SearchToolbar>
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
          dismiss={{ label: "Dismiss error", onclick: () => (errorMessage = "") }}
        >
          {errorMessage}
        </Notice>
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

      {#if installedProvider}
        <Notice
          tone="success"
          banner
        >
          {providerName(installedProvider)} installed
          {#snippet actions()}
            <Button
              size="sm"
              icon={Plug}
              onclick={() => {
                if (installedProvider) connectProvider(installedProvider.providerId);
              }}
            >
              Create connection
            </Button>
          {/snippet}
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
                  variant="secondary"
                >
                  <Plus size={14} />Add source
                </Button>
              {/snippet}
            </EmptyState>
          {:else}
            <ul
              aria-label="Provider sources"
              class="divide-y divide-border-subtle"
            >
              {#each visibleSources as source (source.id)}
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
                        role="alert"
                      >
                        {source.lastError}
                      </span>
                    {:else}
                      <span>
                        {source.availableProviders.length}
                        {source.availableProviders.length === 1 ? "provider" : "providers"}
                      </span>
                      {#if source.publisher}
                        <span aria-hidden="true">&middot;</span>
                        <span>{source.publisher.method === "keyless" ? "Sigstore" : "Public key"}</span>
                      {/if}
                      <span aria-hidden="true">&middot;</span>
                      <span class="truncate">{sourceSchedule(source)}</span>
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
                      variant="ghost"
                      class="hover:text-danger focus-visible:text-danger"
                      icon={Trash}
                    />
                  {/snippet}
                  {#snippet details()}
                    <ProviderSourceDetails
                      {source}
                      pending={!!pending[`source:${source.id}`] || !!pending[`source:${source.id}:remove`]}
                      onsave={(checks, onerror) =>
                        runMutation(
                          `source:${source.id}`,
                          (signal) => changeProviderSourceChecks(source.id, checks, { signal }),
                          onerror,
                        )}
                      installed={providers.filter((provider) => provider.sourceId === source.id).length}
                    />
                  {/snippet}
                </DirectoryRow>
              {/each}
            </ul>

            {#if !visibleSources.length && sources.length}
              <NoResults
                title="No matching sources"
                onclear={() => {
                  sourceSearch = "";
                  sourceStatusFilter = "all";
                }}
              />
            {/if}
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
              {#each visibleProviders as provider (provider.providerId)}
                {const name = $derived(providerName(provider))}
                {const source = $derived(sourcesById.get(provider.sourceId))}
                {const key = $derived(`provider:${provider.providerId}`)}
                {const busy = $derived(!!pending[key])}
                <DirectoryRow
                  {name}
                  title={provider.providerId}
                  icon={Plug}
                  images={iconImages(provider.icon)}
                  detailsLabel={`Releases for ${name}`}
                  detailsDisabled={busy}
                  status={provider.availableUpdate
                    ? { label: "Update available", tone: "warning" }
                    : { label: "Installed", tone: "success" }}
                >
                  {#snippet metadata()}
                    {#if provider.lastUpdateError}
                      <span
                        class="truncate text-danger"
                        title={provider.lastUpdateError}
                        role="alert"
                      >
                        Needs attention: {provider.lastUpdateError}
                      </span>
                    {:else}
                      <span class="shrink-0 font-mono">v{provider.version}</span><span aria-hidden="true">
                        &middot;
                      </span>
                      <span
                        class="truncate"
                        title={sourceLabel(source)}
                      >
                        {sourceLabel(source)}
                      </span>
                    {/if}
                  {/snippet}
                  {#snippet actions()}
                    <ProviderActions
                      {provider}
                      {busy}
                      trusted={!!source && !source.revokedAt}
                      onpolicy={(policy) => changePolicy(provider, policy)}
                      onconnect={() => connectProvider(provider.providerId)}
                      onupdate={() => requestProviderUpdate(provider)}
                      onremove={() => requestProviderRemoval(provider)}
                    />
                  {/snippet}
                  {#snippet details()}
                    <ProviderReleases
                      {provider}
                      {source}
                      {busy}
                      onchoose={() => chooseProviderVersion(provider)}
                      onmutate={(mutation, report) => runMutation(key, mutation, report)}
                    />
                  {/snippet}
                </DirectoryRow>
              {/each}
              {#each visibleAvailableProviders as entry (`${entry.source.id}:${entry.providerId}`)}
                <DirectoryRow
                  inline
                  name={entry.name}
                  title={entry.providerId}
                  detailsLabel={`Releases for ${entry.name}`}
                  icon={Plug}
                  status={{ label: "Available", tone: "info" }}
                >
                  {#snippet metadata()}
                    <span class="shrink-0 font-mono">v{entry.versions[0] ?? "Unknown"}</span><span aria-hidden="true">
                      &middot;
                    </span>
                    <span
                      class="truncate"
                      title={entry.source.repositoryUrl}
                    >
                      {sourceLabel(entry.source)}
                    </span>
                  {/snippet}
                  {#snippet actions()}
                    <IconButton
                      disabled={entry.versions.length === 0}
                      label={`Install ${entry.name}`}
                      onclick={() => release.review(entry.source.id, entry.providerId, "")}
                      title="Install provider"
                      size="sm"
                      variant="success"
                      icon={PackagePlus}
                    />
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
                        <Button
                          size="xs"
                          title={`Preview v${version}`}
                          onclick={() => release.review(entry.source.id, entry.providerId, version)}
                        >
                          v{version}
                        </Button>
                      {:else}
                        <span class="text-meta text-text-muted">No releases listed.</span>
                      {/each}
                    </div>
                  {/snippet}
                </DirectoryRow>
              {/each}
            </ul>
            {#if !visibleProviders.length && !visibleAvailableProviders.length}
              <NoResults
                title="No matching providers"
                onclear={() => {
                  search = "";
                  statusFilter = "all";
                }}
              />
            {/if}
          {/if}
        </section>
      </div>
    </div>
  </div>

  <ProviderReleaseDrawer
    {release}
    busy={!!pending[release.pendingKey]}
    oninstall={installSelectedProvider}
  />

  <AlertDialog.Root
    onOpenChange={changeRemoveOpen}
    bind:open={removeOpen}
  >
    <AlertDialog.Confirm
      title={removalTitle()}
      confirmLabel="Remove"
      busy={removalPending()}
      error={removalErrorMessage}
      onconfirm={confirmRemoval}
    >
      {removalDescription()}
    </AlertDialog.Confirm>
  </AlertDialog.Root>
</div>
