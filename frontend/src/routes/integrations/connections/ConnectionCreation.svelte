<script lang="ts">
import { getErrorMessage } from "$/lib/api/client";
import type { Connection } from "$/lib/api/connections";
import { createConnection, listProviders, type ProviderResponse } from "$/lib/api/generated/client";
import { providerName } from "$/lib/presentation/providers";
import { resolve } from "$app/paths";
import { PackageOpen, Plus, X, ArrowRight } from "@lucide/svelte";
import { Button, EmptyState, Field, IconButton, LoadingState, Notice, Select, TextInput } from "@trakkin/svelte";
import { onDestroy, tick } from "svelte";
type Props = {
  open: boolean;
  oncreated: (connection: Connection) => void;
  onclose: () => void;
  selectedProvider?: string;
};

let { open, oncreated, onclose, selectedProvider = "" }: Props = $props();
let providers = $state<ProviderResponse[]>([]);
let loadingProviders = $state(true);
let providerError = $state("");
let retry = $state(0);
let providerId = $state("");
let appliedSelection = "";
let name = $state("");
let busy = $state(false);
let error = $state("");
const controller = new AbortController();
const { signal } = controller;
$effect(() => {
  if (open)
    void tick().then(() => {
      if (open && !signal.aborted) document.getElementById("connection-name")?.focus();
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
    const result = await listProviders({ signal });
    if (!signal.aborted) providers = result;
  } catch (cause) {
    if (!signal.aborted) providerError = getErrorMessage(cause, "Provider choices could not be loaded");
  } finally {
    if (!signal.aborted) loadingProviders = false;
  }
}
$effect(() => {
  if (selectedProvider !== appliedSelection) {
    appliedSelection = selectedProvider;
    providerId = providers.find((provider) => provider.providerId === selectedProvider)?.providerId ?? "";
  }
  if (!providers.some((provider) => provider.providerId === providerId))
    providerId =
      providers.find((provider) => provider.providerId === selectedProvider)?.providerId ??
      providers[0]?.providerId ??
      "";
});
async function submit(event: SubmitEvent) {
  event.preventDefault();
  if (busy || loadingProviders || providerError || !name.trim() || !providerId) return;
  busy = true;
  error = "";
  try {
    const connection = await createConnection(
      { providerId, displayName: name.trim(), settings: [], secrets: [] },
      { signal },
    );
    if (!signal.aborted) {
      oncreated(connection);
      name = "";
    }
  } catch (cause) {
    if (!signal.aborted) error = getErrorMessage(cause, "The connection could not be created");
  } finally {
    if (!signal.aborted) busy = false;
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
        onclick={onclose}><X size={14} /></IconButton
      >
    </header>
    <form
      class="page-gutter space-y-3 py-3"
      onsubmit={submit}
    >
      <div class="grid gap-3 sm:grid-cols-2">
        <Field
          label="Name"
          for="connection-name"
        >
          <TextInput
            id="connection-name"
            aria-label="Connection name"
            bind:value={name}
            required
            placeholder="My account"
          />
        </Field>
        <Field label="Service"
          ><Select
            ariaLabel="Provider"
            bind:value={providerId}
            items={providers.map((provider) => ({
              value: provider.providerId,
              label: `${providerName(provider)} ${provider.version}`,
            }))}
            required
            disabled={busy || loadingProviders || Boolean(providerError)}
          /></Field
        >
      </div>
      {#if loadingProviders}
        <LoadingState
          inline
          label="Loading providers&hellip;"
        />
      {:else if providerError}
        <Notice
          >{providerError}
          {#snippet actions()}<Button
              size="sm"
              onclick={() => (retry += 1)}>Retry</Button
            >{/snippet}
        </Notice>
      {:else if !providers.length}
        <EmptyState
          compact
          icon={PackageOpen}
          title="No providers installed."
          description="Install a provider for your service first."
        >
          {#snippet actions()}<Button
              size="sm"
              href={resolve("/integrations/providers")}>View providers<ArrowRight size={13} /></Button
            >{/snippet}
        </EmptyState>
      {/if}
      {#if error}<Notice>{error}</Notice>{/if}
      <div class="flex justify-end">
        <Button
          type="submit"
          variant="primary"
          loading={busy}
          disabled={loadingProviders || Boolean(providerError) || !name.trim() || !providerId}
          >{#if busy}Creating connection&hellip;{:else}Continue<ArrowRight
              aria-hidden="true"
              size={14}
            />{/if}</Button
        >
      </div>
    </form>
  </section>{/if}
