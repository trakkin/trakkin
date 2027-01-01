<script lang="ts">
import { resolve } from "$app/paths";
import ArrowRight from "@lucide/svelte/icons/arrow-right";
import PackageOpen from "@lucide/svelte/icons/package-open";
import Plus from "@lucide/svelte/icons/plus";
import X from "@lucide/svelte/icons/x";
import { Button, EmptyState, Field, IconButton, LoadingState, Notice, Select, TextInput } from "@trakkin/svelte";
import { getAbortSignal, onDestroy, tick, untrack } from "svelte";
import { getErrorMessage } from "#/lib/api/client.ts";
import type { ConnectionDirectoryEntry } from "#/lib/api/connections.ts";
import {
  createConnection,
  type ProviderResponse,
  type ProviderSourceResponse,
  listProviders,
  listProviderSources,
} from "#/lib/api/generated/client.ts";
import { type ProviderChoice, providerChoices } from "#/lib/presentation/providers.ts";
import { currentUser } from "#/lib/state/session.ts";
import { providerReleaseWorkflow } from "#/routes/integrations/providers/provider-release-workflow.svelte.ts";
import ProviderReleaseReview from "#/routes/integrations/providers/ProviderReleaseReview.svelte";
import ReleasePolicy from "#/routes/integrations/providers/ReleasePolicy.svelte";

type Props = {
  open: boolean;
  selectedProvider?: string;
  oncreated: (connection: ConnectionDirectoryEntry, reveal: boolean) => void;
  onclose: () => void;
};

let { open, selectedProvider = "", oncreated, onclose }: Props = $props();

const lifetime = new AbortController();
let providers = $state<ProviderChoice[]>([]);
let installed = $state<ProviderResponse[]>([]);
let repositories = $state<ProviderSourceResponse[]>([]);
let providerId = $state("");
let name = $state("");
let loading = $state(true);
let loadError = $state("");
let revision = $state(0);
let busy = $state(false);
let error = $state("");
let appliedSelection = "";
/** Aborted when the form closes. A connection that is still being created then appears in the list instead. */
let visit: AbortSignal;
const release = providerReleaseWorkflow(
  () => repositories,
  () => installed,
  lifetime.signal,
);
const choice = $derived(providers.find((item) => item.value === providerId));
const installation = $derived(choice?.installation);

$effect(() => {
  const selected = open && !loading && !loadError && installation;
  const id = providerId;
  untrack(() => {
    if (selected) release.review(selected.sourceId, id, selected.version);
    else release.close();
  });
});

$effect(() => {
  busy = false;
  if (!open) return;
  visit = getAbortSignal();
  void focusName(visit);
});

$effect(() => {
  if (!open) return;
  void revision;
  void load(getAbortSignal());
});

$effect(() => {
  if (selectedProvider !== appliedSelection) {
    appliedSelection = selectedProvider;
    providerId = providers.find((provider) => provider.value === selectedProvider)?.value ?? "";
  }
  if (!providers.some((provider) => provider.value === providerId))
    providerId = providers.find((provider) => provider.value === selectedProvider)?.value ?? providers[0]?.value ?? "";
});

onDestroy(() => lifetime.abort());

async function focusName(signal: AbortSignal) {
  await tick();
  if (!signal.aborted) document.getElementById("connection-name")?.focus();
}

async function load(signal: AbortSignal) {
  loading = true;
  loadError = "";
  try {
    const loaded = await Promise.all([
      listProviders({ signal }),
      $currentUser?.admin ? listProviderSources({ signal }) : [],
    ]);
    if (signal.aborted) return;
    [installed, repositories] = loaded;
    providers = providerChoices(installed, repositories);
  } catch (cause) {
    if (!signal.aborted) loadError = getErrorMessage(cause, "Couldn't load providers.");
  } finally {
    if (!signal.aborted) loading = false;
  }
}

async function submit(event: SubmitEvent) {
  event.preventDefault();
  if (busy || loading || loadError || !choice) return;
  busy = true;
  error = "";
  const { signal } = lifetime;
  const current = visit;
  const displayName = name.trim() || choice.name;
  const submitted = providerId;
  try {
    if (installation) {
      const added = await install(submitted, current);
      if (!added) return;
      installed = [...installed, added];
      providers = providerChoices(installed, repositories);
    }
    const connection = await createConnection(
      { providerId: submitted, displayName, settings: [], secrets: [] },
      { signal },
    );
    if (signal.aborted) return;
    const unchanged = !current.aborted && (name.trim() || choice?.name) === displayName && providerId === submitted;
    const provider = installed.find((item) => item.providerId === submitted);
    oncreated(
      {
        ...connection,
        icon: null,
        providerIcon: provider?.icon ?? null,
        providerName: provider?.name,
        sources: [],
      },
      unchanged,
    );
    if (unchanged) name = "";
  } catch (cause) {
    if (!current.aborted) error = getErrorMessage(cause, "Couldn't create the connection.");
  } finally {
    if (!current.aborted) busy = false;
  }
}

async function install(id: string, current: AbortSignal) {
  const { signal } = lifetime;
  const reviewed = release.inspection;
  const mutate = release.reviewedMutation();
  if (!reviewed || !mutate || release.providerId !== id)
    throw new Error("Review a compatible release before continuing.");
  const existing = (await listProviders({ signal })).find((provider) => provider.providerId === id);
  if (current.aborted || reviewed !== release.inspection) return;
  if (existing && existing.indexDigest !== reviewed.indexDigest)
    throw new Error("A different release has been installed. Reopen the connection form.");
  const added = existing ?? (await mutate(signal));
  return current.aborted ? undefined : added;
}
</script>

{#if open}
  <section
    aria-label="New connection"
    id="connection-composer"
    class="min-h-0 overflow-y-auto border-b border-border-strong bg-surface-raised/20"
  >
    <header class="page-gutter flex items-center justify-between pt-3">
      <h2 class="flex items-center gap-2 text-label font-medium"><Plus size={14} />New connection</h2>
      <IconButton
        label="Close new connection"
        onclick={onclose}
      >
        <X size={14} />
      </IconButton>
    </header>
    <form
      class="page-gutter space-y-3 py-3"
      onsubmit={submit}
    >
      <div class="grid gap-3 sm:grid-cols-2">
        <Field label="Service">
          <Select
            ariaLabel="Provider"
            bind:value={providerId}
            items={providers.map((provider) => ({ value: provider.value, label: provider.label }))}
            required
            disabled={busy || loading || !!loadError}
          />
        </Field>
        <Field
          label="Name"
          for="connection-name"
        >
          <TextInput
            id="connection-name"
            aria-label="Connection name"
            bind:value={name}
            placeholder={choice?.name}
          />
        </Field>
      </div>
      {#if loading}
        <LoadingState
          inline
          label="Loading providers&hellip;"
        />
      {:else if loadError}
        <Notice>
          {loadError}
          {#snippet actions()}
            <Button
              size="sm"
              onclick={() => revision++}
            >
              Retry
            </Button>
          {/snippet}
        </Notice>
      {:else if !providers.length}
        <EmptyState
          compact
          icon={PackageOpen}
          title="No providers available."
          description={$currentUser?.admin
            ? "Check that a source you trust lists a provider for this service."
            : "Ask an administrator to install a provider for your service."}
        >
          {#snippet actions()}
            {#if $currentUser?.admin}
              <Button
                size="sm"
                href={resolve("integrations/sources")}
              >
                View provider sources<ArrowRight size={13} />
              </Button>
            {/if}
          {/snippet}
        </EmptyState>
      {:else if installation}
        {#if release.loading}
          <LoadingState
            inline
            label="Inspecting release&hellip;"
          />
        {:else if release.error}
          <Notice>
            {release.error}
            {#snippet actions()}
              <Button
                size="sm"
                onclick={() => release.inspect()}
              >
                Retry inspection
              </Button>
            {/snippet}
          </Notice>
        {:else if release.inspection}
          <ReleasePolicy
            {release}
            disabled={busy}
          />
          <ProviderReleaseReview
            inspection={release.inspection}
            source={release.source}
          />
        {/if}
      {/if}
      {#if error}<Notice>{error}</Notice>{/if}
      <div class="flex flex-wrap items-center justify-end gap-3">
        {#if installation && release.inspection}
          <p class="mr-auto text-label text-text-secondary">
            Continue to install this release and create a connection.
          </p>
        {/if}
        <Button
          type="submit"
          variant="primary"
          loading={busy}
          disabled={loading || !!loadError || !providerId || !!(installation && release.disabled)}
        >
          {#if busy}
            Preparing connection&hellip;
          {:else}
            Continue<ArrowRight
              aria-hidden="true"
              size={14}
            />
          {/if}
        </Button>
      </div>
    </form>
  </section>
{/if}
