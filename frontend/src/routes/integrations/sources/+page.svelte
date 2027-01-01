<script lang="ts">
import Plus from "@lucide/svelte/icons/plus";
import ShieldCheck from "@lucide/svelte/icons/shield-check";
import Trash from "@lucide/svelte/icons/trash";
import {
  AlertDialog,
  Button,
  EmptyState,
  IconButton,
  LoadingState,
  NoResults,
  Notice,
  RefreshButton,
  SearchToolbar,
  Select,
  Switch,
  UnavailableState,
} from "@trakkin/svelte";
import { countLabel } from "@trakkin/svelte/format";
import {
  createProviderSource,
  deleteProviderSource,
  refreshProviderSource,
  updateProviderSourceChecks,
  updateProviderSourceTrust,
  type CreateProviderSourceRequest,
  type ProviderSource,
} from "#/lib/api/generated/client.ts";
import DirectoryRow from "#/lib/components/DirectoryRow.svelte";
import { integrations } from "#/lib/components/layout/navigation.ts";
import SectionFrame from "#/lib/components/layout/SectionFrame.svelte";
import { formatInterval } from "#/lib/presentation/format.ts";
import { onCreateAction } from "#/lib/state/create-action.svelte.ts";
import { ProviderDirectory } from "#/routes/integrations/provider-directory.svelte.ts";
import ProviderSourceDetails from "#/routes/integrations/sources/ProviderSourceDetails.svelte";
import ProviderSourceEditor from "#/routes/integrations/sources/ProviderSourceEditor.svelte";

const statuses = [
  { value: "all", label: "All sources" },
  { value: "trusted", label: "Trusted" },
  { value: "revoked", label: "Trust revoked" },
  { value: "issues", label: "Needs attention" },
];
const directory = new ProviderDirectory();
let search = $state("");
let statusFilter = $state("all");
let editorOpen = $state(false);
let added = $state.raw<ProviderSource>();
let removing = $state.raw<ProviderSource>();
let removeOpen = $state(false);
let removeError = $state("");
const needle = $derived(search.trim().toLowerCase());
const visible = $derived(
  directory.sources.filter(
    (source) =>
      (statusFilter === "all" ||
        (statusFilter === "trusted" && !source.revokedAt) ||
        (statusFilter === "revoked" && !!source.revokedAt) ||
        (statusFilter === "issues" && !!source.lastError)) &&
      `${source.repositoryUrl} ${source.availableProviders.map((provider) => provider.providerId).join(" ")}`
        .toLowerCase()
        .includes(needle),
  ),
);

onCreateAction(
  () => directory.loaded,
  () => (editorOpen = true),
);

function sourceStatus(source: ProviderSource) {
  if (source.revokedAt) return { label: "Trust revoked", tone: "neutral" } as const;
  if (source.lastError) return { label: "Needs attention", tone: "warning" } as const;
  return { label: "Trusted", tone: "success" } as const;
}

function schedule({ intervalMinutes, revokedAt }: ProviderSource) {
  if (!intervalMinutes) return "Checks only when you ask";
  if (revokedAt) return "Checks paused";
  return `Checks every ${formatInterval(intervalMinutes)}`;
}

function installed(source: ProviderSource) {
  return directory.providers.filter((provider) => provider.sourceId === source.id).length;
}

function add(input: CreateProviderSourceRequest, onerror: (message: string) => void) {
  return directory.change(
    "add",
    async (signal) => {
      added = await createProviderSource(input, { signal });
    },
    onerror,
  );
}

function confirmRemoval(source: ProviderSource) {
  removing = source;
  removeError = "";
  removeOpen = true;
}

async function remove() {
  if (!removing) return;
  const { id } = removing;
  const removed = await directory.change(
    id,
    (signal) => deleteProviderSource(id, { signal }),
    (message) => (removeError = message),
  );
  if (removed) removeOpen = false;
}
</script>

<SectionFrame
  section={integrations}
  refresh={{ label: "Refresh sources", loading: directory.loading, onclick: directory.load }}
>
  <SearchToolbar
    label="Source filters"
    searchLabel="Search sources"
    bind:value={search}
  >
    {#snippet filters()}
      <Select
        ariaLabel="Source status"
        items={statuses}
        bind:value={statusFilter}
        class="min-w-0 flex-1 sm:w-40 sm:flex-none"
      />
    {/snippet}
    {#snippet actions()}
      <Button
        id="add-provider-source"
        variant="primary"
        icon={Plus}
        disabled={!directory.loaded}
        onclick={() => (editorOpen = true)}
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
      dismiss={{ label: "Dismiss source confirmation", onclick: () => (added = undefined) }}
    >
      <p class="font-medium text-text-primary">
        {added.revokedAt ? "Repository added for browsing" : "Repository trusted"}
      </p>
      <p class="font-mono text-meta break-all text-text-muted">{added.repositoryUrl}</p>
    </Notice>
  {/if}
  {#if !directory.loaded && directory.error}
    <UnavailableState
      title="Sources unavailable"
      description={directory.error}
      onretry={directory.load}
    />
  {:else if !directory.loaded}
    <LoadingState label="Loading sources&hellip;" />
  {:else if !directory.sources.length}
    <EmptyState
      fill
      icon={ShieldCheck}
      title="No provider sources"
      description="Add a repository to browse its providers. You can decide whether to trust it later."
    >
      {#snippet actions()}
        <Button
          size="sm"
          icon={Plus}
          onclick={() => (editorOpen = true)}
        >
          Add source
        </Button>
      {/snippet}
    </EmptyState>
  {:else if !visible.length}
    <NoResults
      fill
      title="No matching sources"
      onclear={() => {
        search = "";
        statusFilter = "all";
      }}
    />
  {:else}
    <ul
      aria-label="Provider sources"
      class="min-h-0 flex-1 divide-y divide-border-subtle overflow-y-auto"
    >
      {#each visible as source (source.id)}
        {const busy = $derived(directory.busy(source.id))}
        <DirectoryRow
          name={source.repositoryUrl}
          icon={ShieldCheck}
          status={sourceStatus(source)}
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
              <span>{countLabel(source.availableProviders.length, "provider")}</span>
              {#if source.publisher}
                <span aria-hidden="true">&middot;</span>
                <span>{source.publisher.method === "keyless" ? "Sigstore" : "Public key"}</span>
              {/if}
              <span aria-hidden="true">&middot;</span>
              <span class="truncate">{schedule(source)}</span>
            {/if}
          {/snippet}
          {#snippet actions()}
            <Switch
              aria-label={`Allow providers from ${source.repositoryUrl} to run`}
              bind:checked={
                () => !source.revokedAt,
                (trusted) =>
                  void directory.change(source.id, (signal) =>
                    updateProviderSourceTrust(source.id, { trusted: !!trusted }, { signal }),
                  )
              }
              disabled={busy}
            />
            <RefreshButton
              size="sm"
              loading={busy}
              label={`Refresh ${source.repositoryUrl}`}
              onclick={() => directory.change(source.id, (signal) => refreshProviderSource(source.id, { signal }))}
            />
            <IconButton
              size="sm"
              variant="ghost"
              class="hover:text-danger focus-visible:text-danger"
              label={`Remove source ${source.repositoryUrl}`}
              title="Remove source"
              icon={Trash}
              disabled={busy}
              onclick={() => confirmRemoval(source)}
            />
          {/snippet}
          {#snippet details()}
            <ProviderSourceDetails
              {source}
              {busy}
              installed={installed(source)}
              onsave={(intervalMinutes, onerror) =>
                directory.change(
                  source.id,
                  (signal) => updateProviderSourceChecks(source.id, { intervalMinutes }, { signal }),
                  onerror,
                )}
            />
          {/snippet}
        </DirectoryRow>
      {/each}
    </ul>
  {/if}
</SectionFrame>

<ProviderSourceEditor
  bind:open={editorOpen}
  onsave={add}
/>

<AlertDialog.Root bind:open={removeOpen}>
  <AlertDialog.Confirm
    title="Remove provider source?"
    confirmLabel="Remove source"
    busy={!!removing && directory.busy(removing.id)}
    error={removeError}
    onconfirm={remove}
  >
    {#if removing}
      {installed(removing)
        ? `Uninstall the providers from ${removing.repositoryUrl} before removing this source.`
        : `Trakkin will stop checking ${removing.repositoryUrl} for releases.`}
    {/if}
  </AlertDialog.Confirm>
</AlertDialog.Root>
