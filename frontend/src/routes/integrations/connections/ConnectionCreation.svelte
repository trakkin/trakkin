<script lang="ts">
import { resolve } from "$app/paths";
import ArrowRight from "@lucide/svelte/icons/arrow-right";
import PackageOpen from "@lucide/svelte/icons/package-open";
import Plus from "@lucide/svelte/icons/plus";
import X from "@lucide/svelte/icons/x";
import { Button, EmptyState, Field, IconButton, LoadingState, Notice, Select, TextInput } from "@trakkin/svelte";
import { onDestroy, tick, untrack } from "svelte";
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
import { currentUser, sessionRequest } from "#/lib/state/session.ts";
import { providerReleaseWorkflow } from "#/routes/integrations/providers/provider-release-workflow.svelte.ts";
import ProviderReleaseReview from "#/routes/integrations/providers/ProviderReleaseReview.svelte";
import ReleasePolicy from "#/routes/integrations/providers/ReleasePolicy.svelte";
type Props = {
  open: boolean;
  oncreated: (connection: ConnectionDirectoryEntry, reveal: boolean) => void;
  onclose: () => void;
  selectedProvider?: string;
};

let { open, oncreated, onclose, selectedProvider = "" }: Props = $props();
let providers = $state<ProviderChoice[]>([]);
let loadingProviders = $state(true);
let providerError = $state("");
let retry = $state(0);
let providerId = $state("");
let appliedSelection = "";
let name = $state("");
let busy = $state(false);
let error = $state("");
const controller = new AbortController();
const requestScope = sessionRequest();
const signal = AbortSignal.any([controller.signal, requestScope.signal]);
let repositories = $state<ProviderSourceResponse[]>([]);
let installed = $state<ProviderResponse[]>([]);
const release = providerReleaseWorkflow(
  () => repositories,
  () => installed,
  signal,
);
const choice = $derived(providers.find((item) => item.value === providerId));
const installation = $derived(choice?.installation);
$effect(() => {
  const selected = open && !loadingProviders && !providerError && installation;
  const id = providerId;
  untrack(() => {
    if (selected) release.review(selected.sourceId, id, selected.version);
    else release.close();
  });
});
let session = 0;
$effect(() => {
  const visible = open;
  const current = ++session;
  busy = false;
  if (visible)
    void tick().then(() => {
      if (open && session === current && !signal.aborted) document.getElementById("connection-name")?.focus();
    });
});
onDestroy(() => controller.abort());
$effect(() => {
  if (!open) return;
  void retry;
  const request = new AbortController();
  void loadProviders(AbortSignal.any([signal, request.signal]));
  return () => request.abort();
});

async function loadProviders(signal: AbortSignal) {
  loadingProviders = true;
  providerError = "";
  try {
    const result = await Promise.all([
      listProviders({ signal }),
      $currentUser?.admin ? listProviderSources({ signal }) : [],
    ]);
    if (!signal.aborted) {
      [installed, repositories] = result;
      providers = providerChoices(installed, repositories);
    }
  } catch (cause) {
    if (!signal.aborted) providerError = getErrorMessage(cause, "Provider choices could not be loaded");
  } finally {
    if (!signal.aborted) loadingProviders = false;
  }
}
$effect(() => {
  if (selectedProvider !== appliedSelection) {
    appliedSelection = selectedProvider;
    providerId = providers.find((provider) => provider.value === selectedProvider)?.value ?? "";
  }
  if (!providers.some((provider) => provider.value === providerId))
    providerId = providers.find((provider) => provider.value === selectedProvider)?.value ?? providers[0]?.value ?? "";
});
async function submit(event: SubmitEvent) {
  event.preventDefault();
  if (busy || loadingProviders || providerError || !choice) return;
  busy = true;
  error = "";
  const submittedSession = session;
  const submittedName = name.trim() || choice.name;
  const submittedProvider = providerId;
  try {
    if (installation) {
      const reviewed = release.inspection;
      const mutate = release.reviewedMutation();
      if (!reviewed || !mutate || release.providerId !== submittedProvider)
        throw new Error("Review a compatible release before continuing.");
      const current = (await listProviders({ signal })).find((provider) => provider.providerId === submittedProvider);
      if (!open || session !== submittedSession || signal.aborted || reviewed !== release.inspection) return;
      if (current && current.indexDigest !== reviewed.indexDigest)
        throw new Error("A different release has been installed. Reopen the connection form.");
      const added = current ?? (await mutate(signal));
      if (!added || !open || signal.aborted || session !== submittedSession) return;
      installed = [...installed, added];
      providers = providerChoices(installed, repositories);
    }
    const connection = await createConnection(
      { providerId: submittedProvider, displayName: submittedName, settings: [], secrets: [] },
      { signal },
    );
    if (!signal.aborted) {
      const owns =
        open &&
        session === submittedSession &&
        (name.trim() || choice?.name) === submittedName &&
        providerId === submittedProvider;
      const provider = installed.find((item) => item.providerId === submittedProvider);
      oncreated(
        {
          ...connection,
          icon: null,
          providerIcon: provider?.icon ?? null,
          providerName: provider?.name,
          sources: [],
        },
        owns,
      );
      if (owns) name = "";
    }
  } catch (cause) {
    if (!signal.aborted && session === submittedSession)
      error = getErrorMessage(cause, "The connection could not be created");
  } finally {
    if (session === submittedSession) busy = false;
  }
}
</script>

{#if open}<section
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
            disabled={busy || loadingProviders || Boolean(providerError)}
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
      {#if loadingProviders}
        <LoadingState
          inline
          label="Loading providers&hellip;"
        />
      {:else if providerError}
        <Notice>
          {providerError}
          {#snippet actions()}<Button
              size="sm"
              onclick={() => (retry += 1)}
            >
              Retry
            </Button>{/snippet}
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
          {#snippet actions()}{#if $currentUser?.admin}<Button
                size="sm"
                href={resolve("integrations/sources")}
              >
                View provider sources<ArrowRight size={13} />
              </Button>{/if}{/snippet}
        </EmptyState>
      {:else if installation}
        {#if release.loading}<LoadingState
            inline
            label="Inspecting release&hellip;"
          />
        {:else if release.error}<Notice>
            {release.error}
            {#snippet actions()}<Button
                size="sm"
                onclick={() => void release.inspect()}
              >
                Retry inspection
              </Button>{/snippet}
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
          disabled={loadingProviders ||
            Boolean(providerError) ||
            !providerId ||
            Boolean(installation && release.disabled)}
        >
          {#if busy}Preparing connection&hellip;{:else}Continue<ArrowRight
              aria-hidden="true"
              size={14}
            />{/if}
        </Button>
      </div>
    </form>
  </section>{/if}
