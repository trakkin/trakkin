<script lang="ts">
import { Button, LoadingState, Notice } from "@trakkin/svelte";
import { getAbortSignal, untrack } from "svelte";
import {
  getCallbackEndpoint,
  getProfile,
  type ConnectionChecks as Checks,
  type ConnectionDirectoryEntry,
  type ConnectionLibrary,
} from "#/lib/api/generated/client.ts";
import type { ConnectionSettingsState } from "#/routes/integrations/connections/connection-settings.svelte.ts";
import ConnectionAuthentication from "#/routes/integrations/connections/ConnectionAuthentication.svelte";
import ConnectionCallbacks from "#/routes/integrations/connections/ConnectionCallbacks.svelte";
import ConnectionChecks from "#/routes/integrations/connections/ConnectionChecks.svelte";
import ConnectionConfiguration from "#/routes/integrations/connections/ConnectionConfiguration.svelte";

type Props = {
  connection: ConnectionDirectoryEntry;
  settings: ConnectionSettingsState;
  libraries?: ConnectionLibrary[];
  accountName: string;
  providerName?: string;
  discovering: boolean;
  signal: AbortSignal;
  onchecks: (checks: Checks) => void;
};

let { connection, settings, libraries, accountName, providerName, discovering, signal, onchecks }: Props = $props();

let callbackUrl = $state("");
let follow = $state<string | null>();

$effect(() => {
  const available = libraries?.filter((library) => library.included && library.availability === "available") ?? [];
  callbackUrl = "";
  follow = undefined;
  void loadSupport(
    untrack(() => connection.id),
    available,
    getAbortSignal(),
  );
});

// Each library can support a different way to follow changes on the same connection.
async function loadSupport(id: string, available: ConnectionLibrary[], signal: AbortSignal) {
  for (const library of available) {
    try {
      const profile = await getProfile(library.id, { signal });
      if (signal.aborted) return;
      follow ||= profile.follow ?? null;
      if (profile.callbacks && !callbackUrl) {
        const { path } = await getCallbackEndpoint(id, { signal });
        if (signal.aborted) return;
        callbackUrl = new URL(path, window.location.href).href;
      }
      if (callbackUrl && follow) return;
    } catch {
      if (signal.aborted) return;
    }
  }
}
</script>

{#if settings.error}
  <Notice banner>
    {settings.error}
    {#snippet actions()}
      <Button
        size="sm"
        onclick={() => settings.refresh()}
      >
        Retry
      </Button>
    {/snippet}
  </Notice>
{/if}
{#if settings.inspection}
  {const inspection = $derived(settings.inspection)}
  {#if inspection.fields.length}
    <ConnectionConfiguration
      {settings}
      {inspection}
    />
  {/if}
  {#if connection.status !== "pending"}
    <ConnectionChecks
      {connection}
      {follow}
      {signal}
      onsaved={onchecks}
    />
  {/if}
  {#if callbackUrl}<ConnectionCallbacks url={callbackUrl} />{/if}
  <ConnectionAuthentication
    {settings}
    {inspection}
    {accountName}
    {providerName}
    {discovering}
  />
{:else if settings.loading}
  <LoadingState label="Loading settings&hellip;" />
{/if}
