<script lang="ts">
import { resolve } from "$app/paths";
import Cable from "@lucide/svelte/icons/cable";
import PackageOpen from "@lucide/svelte/icons/package-open";
import Plug from "@lucide/svelte/icons/plug";
import Plus from "@lucide/svelte/icons/plus";
import {
  AlertDialog,
  Button,
  EmptyState,
  LoadingState,
  NoResults,
  Notice,
  SearchToolbar,
  Select,
  UnavailableState,
} from "@trakkin/svelte";
import {
  changeProviderUpdatePolicy,
  type ProviderResponse as Provider,
  removeProvider,
} from "#/lib/api/generated/client.ts";
import DirectoryRow from "#/lib/components/DirectoryRow.svelte";
import { integrations } from "#/lib/components/layout/navigation.ts";
import SectionFrame from "#/lib/components/layout/SectionFrame.svelte";
import { iconImages } from "#/lib/presentation/artwork.ts";
import { newConnectionHref } from "#/lib/presentation/links.ts";
import { providerName, publishedId, sourceLabel } from "#/lib/presentation/providers.ts";
import { ProviderDirectory } from "#/routes/integrations/provider-directory.svelte.ts";
import AvailableProviderRow from "#/routes/integrations/providers/AvailableProviderRow.svelte";
import { providerReleaseWorkflow } from "#/routes/integrations/providers/provider-release-workflow.svelte.ts";
import ProviderActions from "#/routes/integrations/providers/ProviderActions.svelte";
import ProviderReleaseDrawer from "#/routes/integrations/providers/ProviderReleaseDrawer.svelte";
import ProviderReleases from "#/routes/integrations/providers/ProviderReleases.svelte";

const addSourceHref = resolve("integrations/sources?create=1");
const statuses = [
  { value: "all", label: "All providers" },
  { value: "installed", label: "Installed" },
  { value: "available", label: "Available" },
  { value: "updates", label: "Updates available" },
];
const directory = new ProviderDirectory(() => release.synchronize());
const release = providerReleaseWorkflow(
  () => directory.sources,
  () => directory.providers,
  directory.signal,
);
let search = $state("");
let statusFilter = $state("all");
let added = $state.raw<Provider>();
let removing = $state.raw<Provider>();
let removeOpen = $state(false);
let removeError = $state("");
const sources = $derived(new Map(directory.sources.map((source) => [source.id, source])));
const installedIds = $derived(new Set(directory.providers.map(({ providerId }) => providerId)));
const available = $derived(
  directory.sources
    .flatMap((source) => source.availableProviders.map((provider) => ({ ...provider, source })))
    .filter(({ providerId }) => !installedIds.has(providerId))
    .toSorted((left, right) => publishedId(left.providerId).localeCompare(publishedId(right.providerId))),
);
const needle = $derived(search.trim().toLowerCase());
const visibleInstalled = $derived(
  directory.providers.filter(
    (provider) =>
      statusFilter !== "available" &&
      (statusFilter !== "updates" || provider.availableUpdate) &&
      `${provider.name ?? ""} ${provider.providerId} ${sourceLabel(sources.get(provider.sourceId))}`
        .toLowerCase()
        .includes(needle),
  ),
);
const visibleAvailable = $derived(
  available.filter(
    ({ providerId, source }) =>
      (statusFilter === "all" || statusFilter === "available") &&
      `${providerId} ${sourceLabel(source)}`.toLowerCase().includes(needle),
  ),
);

async function install(report: (message: string) => void) {
  const mutate = release.reviewedMutation();
  if (!mutate) return;
  const reviewed = release.inspection;
  await directory.change(
    release.providerId,
    async (signal) => {
      added = (await mutate(signal)) ?? added;
    },
    (message) => {
      if (reviewed === release.inspection) report(message);
      else directory.error = message;
    },
  );
}

function reviewUpdate({ sourceId, providerId, updatePolicy, availableUpdate }: Provider) {
  if (!availableUpdate || updatePolicy === "pinned") return;
  release.review(sourceId, providerId, availableUpdate.version);
  if (!release.open) directory.error = "The update is no longer listed. Refresh the provider source and try again.";
}

function chooseVersion({ sourceId, providerId, version }: Provider) {
  const versions = sources
    .get(sourceId)
    ?.availableProviders.find((available) => available.providerId === providerId)?.versions;
  release.review(sourceId, providerId, versions?.includes(version) ? version : "");
  if (!release.open) directory.error = "The source doesn't list any versions. Refresh it and try again.";
}

async function changePolicy({ providerId, updatePolicy: current }: Provider, updatePolicy: Provider["updatePolicy"]) {
  if (updatePolicy === current) return;
  await directory.change(providerId, (signal) => changeProviderUpdatePolicy(providerId, { updatePolicy }, { signal }));
}

function confirmRemoval(provider: Provider) {
  removing = provider;
  removeError = "";
  removeOpen = true;
}

async function remove() {
  if (!removing) return;
  const { providerId } = removing;
  const removed = await directory.change(
    providerId,
    (signal) => removeProvider(providerId, { signal }),
    (message) => (removeError = message),
  );
  if (removed) removeOpen = false;
}
</script>

<SectionFrame
  section={integrations}
  refresh={{ label: "Refresh providers", loading: directory.loading, onclick: directory.load }}
>
  <SearchToolbar
    label="Provider filters"
    searchLabel="Search providers"
    bind:value={search}
  >
    {#snippet filters()}
      <Select
        ariaLabel="Provider status"
        items={statuses}
        bind:value={statusFilter}
        class="min-w-0 flex-1 sm:w-40 sm:flex-none"
      />
    {/snippet}
    {#snippet actions()}
      <Button
        variant="primary"
        icon={Plus}
        href={addSourceHref}
      >
        Add source
      </Button>
    {/snippet}
  </SearchToolbar>
  {#if directory.error && directory.loaded}
    <Notice
      banner
      dismiss={{ label: "Dismiss error", onclick: () => (directory.error = "") }}
    >
      {directory.error}
    </Notice>
  {/if}
  {#if added}
    <Notice
      tone="success"
      banner
    >
      {providerName(added)} installed
      {#snippet actions()}
        {#if added}
          <Button
            size="sm"
            icon={Cable}
            href={newConnectionHref(added.providerId)}
          >
            New connection
          </Button>
        {/if}
      {/snippet}
    </Notice>
  {/if}
  {#if !directory.loaded && directory.error}
    <UnavailableState
      title="Providers unavailable"
      description={directory.error}
      onretry={directory.load}
    />
  {:else if !directory.loaded}
    <LoadingState label="Loading providers&hellip;" />
  {:else if !directory.providers.length && !available.length}
    <EmptyState
      fill
      icon={PackageOpen}
      title="No providers available"
      description="Add a source that lists a provider for your service."
    >
      {#snippet actions()}
        <Button
          size="sm"
          icon={Plus}
          href={addSourceHref}
        >
          Add source
        </Button>
      {/snippet}
    </EmptyState>
  {:else if !visibleInstalled.length && !visibleAvailable.length}
    <NoResults
      fill
      title="No matching providers"
      onclear={() => {
        search = "";
        statusFilter = "all";
      }}
    />
  {:else}
    <ul
      aria-label="Providers"
      class="min-h-0 flex-1 divide-y divide-border-subtle overflow-y-auto"
    >
      {#each visibleInstalled as provider (provider.providerId)}
        {const name = $derived(providerName(provider))}
        {const source = $derived(sources.get(provider.sourceId))}
        {const busy = $derived(directory.busy(provider.providerId))}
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
              <span class="shrink-0 font-mono">v{provider.version}</span>
              <span aria-hidden="true">&middot;</span>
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
              onupdate={() => reviewUpdate(provider)}
              onremove={() => confirmRemoval(provider)}
            />
          {/snippet}
          {#snippet details()}
            <ProviderReleases
              {provider}
              {source}
              {busy}
              onchoose={() => chooseVersion(provider)}
              onmutate={(run, onerror) => directory.change(provider.providerId, run, onerror)}
            />
          {/snippet}
        </DirectoryRow>
      {/each}
      {#each visibleAvailable as provider (`${provider.source.id}:${provider.providerId}`)}
        <AvailableProviderRow
          {provider}
          source={provider.source}
          onreview={(version) => release.review(provider.source.id, provider.providerId, version)}
        />
      {/each}
    </ul>
  {/if}
</SectionFrame>

<ProviderReleaseDrawer
  {release}
  busy={directory.busy(release.providerId)}
  oninstall={install}
/>

<AlertDialog.Root bind:open={removeOpen}>
  <AlertDialog.Confirm
    title="Remove provider?"
    confirmLabel="Remove provider"
    busy={!!removing && directory.busy(removing.providerId)}
    error={removeError}
    onconfirm={remove}
  >
    {#if removing}This uninstalls {providerName(removing)} for everyone on this server.{/if}
  </AlertDialog.Confirm>
</AlertDialog.Root>
