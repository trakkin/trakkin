<script lang="ts">
import Cable from "@lucide/svelte/icons/cable";
import Ellipsis from "@lucide/svelte/icons/ellipsis";
import Pencil from "@lucide/svelte/icons/pencil";
import Trash from "@lucide/svelte/icons/trash";
import { Button, Chip, DropdownMenu, IconButton, Notice, Tabs } from "@trakkin/svelte";
import { countLabel, formatTimestamp } from "@trakkin/svelte/format";
import { onDestroy, untrack } from "svelte";
import { getErrorMessage } from "#/lib/api/client.ts";
import { DiscoveryFailure, waitForDiscovery } from "#/lib/api/connections.ts";
import {
  cancelDiscovery,
  getLatestDiscovery,
  startDiscovery,
  type Connection,
  type ConnectionChecks,
  type ConnectionDirectoryEntry,
  type ConnectionDiscovery,
  type ConnectionLibrary,
} from "#/lib/api/generated/client.ts";
import DirectoryRow from "#/lib/components/DirectoryRow.svelte";
import { iconImages } from "#/lib/presentation/artwork.ts";
import { connectionStatuses, connectionSummary } from "#/lib/presentation/connections.ts";
import { connectionSettings } from "#/routes/integrations/connections/connection-settings.svelte.ts";
import ConnectionLibraries from "#/routes/integrations/connections/ConnectionLibraries.svelte";
import ConnectionSettings from "#/routes/integrations/connections/ConnectionSettings.svelte";

type Props = {
  connection: ConnectionDirectoryEntry;
  expanded: boolean;
  ontoggle: () => void;
  onaction: (action: "rename" | "delete", trigger: HTMLElement | null) => void;
  onconfigured: (connection: Connection, failure?: DiscoveryFailure) => void;
  onchecks: (checks: ConnectionChecks) => void;
  onlibraries: (libraries: ConnectionLibrary[], discovered?: boolean) => void;
};

let { connection, expanded, ontoggle, onaction, onconfigured, onchecks, onlibraries }: Props = $props();

const detailsId = $props.id();
const lifetime = new AbortController();
const { signal } = lifetime;
const settings = connectionSettings({
  connection: () => connection,
  signal,
  discover,
  onconfigured: (updated) => onconfigured(updated),
  onmessage: (message) => (error = message),
});
let section = $state(untrack(() => (connection.libraries.length ? "libraries" : "settings")));
let actionTrigger = $state<HTMLButtonElement | null>(null);
let discovery = $state<{ id?: string }>();
let error = $state("");
const libraries = $derived(connection.libraries);
const discovering = $derived(!!discovery);
const providerName = $derived(connection.providerName?.trim() || undefined);
const accountName = $derived(settings.auth.step?.accounts[0]?.displayName ?? libraries[0]?.accountDisplayName ?? "");
const visibleLibraries = $derived(
  expanded && section === "settings" && connection.status === "ready" ? libraries : undefined,
);
const summary = $derived(
  connectionSummary(
    connection,
    providerName,
    accountName,
    libraries.length ? countLabel(libraries.length, "library", "libraries") : "",
  ),
);

$effect(() => {
  if (expanded) untrack(() => void load());
});

onDestroy(() => lifetime.abort());

function report(cause: unknown) {
  if (!signal.aborted) error = getErrorMessage(cause, "Couldn't update the connection.");
}

async function load() {
  if (settings.inspection || settings.loading) return;
  const { revision } = settings;
  void settings.refresh(revision);
  try {
    const running = await getLatestDiscovery(connection.id, { signal });
    if (!signal.aborted && running && !running.terminal) void discover(revision, running);
  } catch (cause) {
    report(cause);
  }
}

async function discover(revision = settings.revision, running?: ConnectionDiscovery) {
  if (discovery) return;
  discovery = {};
  error = "";
  try {
    const started = running ?? (await startDiscovery(connection.id, { signal }));
    if (signal.aborted) return;
    if (!started.terminal) discovery.id = started.id;
    const found = await waitForDiscovery(connection.id, started, signal);
    if (signal.aborted) return;
    onlibraries(found, true);
  } catch (cause) {
    if (signal.aborted) return;
    if (cause instanceof DiscoveryFailure) onconfigured({ ...connection, status: "unavailable" }, cause);
    else report(cause);
    return;
  } finally {
    discovery = undefined;
  }
  await settings.refresh(revision);
}

async function cancel() {
  if (!discovery?.id) return;
  try {
    await cancelDiscovery(connection.id, discovery.id, { signal });
  } catch (cause) {
    report(cause);
  }
}
</script>

<DirectoryRow
  inline
  name={connection.displayName}
  icon={Cable}
  images={iconImages(connection.icon, connection.providerIcon)}
  status={connection.retryAt && connection.status === "unavailable"
    ? { label: "Retry scheduled", tone: "warning" }
    : connectionStatuses[connection.status]}
  disclosure={{ expanded, controls: detailsId, toggle: ontoggle }}
>
  {#snippet metadata()}
    <span
      class="truncate"
      title={summary}
    >
      {summary}
    </span>
  {/snippet}
  {#snippet actions()}
    <DropdownMenu.Root>
      <DropdownMenu.Trigger bind:ref={actionTrigger}>
        {#snippet child({ props })}
          <IconButton
            {...props}
            size="sm"
            variant="ghost"
            label={`Actions for ${connection.displayName}`}
            icon={Ellipsis}
          />
        {/snippet}
      </DropdownMenu.Trigger>
      <DropdownMenu.Content align="end">
        <DropdownMenu.Item onSelect={() => onaction("rename", actionTrigger)}>
          <Pencil
            size={14}
            aria-hidden="true"
          />Rename connection
        </DropdownMenu.Item>
        <DropdownMenu.Item
          tone="danger"
          onSelect={() => onaction("delete", actionTrigger)}
        >
          <Trash
            size={14}
            aria-hidden="true"
          />Disconnect account
        </DropdownMenu.Item>
      </DropdownMenu.Content>
    </DropdownMenu.Root>
  {/snippet}
  {#if error}
    <Notice
      banner
      dismiss={{ label: "Dismiss error", onclick: () => (error = "") }}
    >
      {error}
    </Notice>
  {/if}
  <div
    id={detailsId}
    hidden={!expanded}
    class="bg-surface-panel/50"
  >
    {#if connection.status === "unavailable" && connection.discoveryError && !discovering}
      <Notice
        banner
        tone="warning"
      >
        {connection.discoveryError}
        {#if connection.retryAt}Trakkin will try again at {formatTimestamp(connection.retryAt)}.{/if}
        {#snippet actions()}
          {#if connection.retryAt}
            <Button
              size="sm"
              disabled={settings.busy || settings.auth.busy}
              onclick={() => discover()}
            >
              Retry
            </Button>
          {/if}
        {/snippet}
      </Notice>
    {/if}
    <Tabs.Root bind:value={section}>
      <div class="page-gutter border-t border-border-subtle">
        <Tabs.List aria-label={`${connection.displayName} sections`}>
          <Tabs.Trigger value="libraries">
            Libraries <Chip
              size="xs"
              class="ml-1.5"
            >
              {libraries.length}
            </Chip>
          </Tabs.Trigger>
          <Tabs.Trigger value="settings">Settings and account</Tabs.Trigger>
        </Tabs.List>
      </div>
      <Tabs.Content
        value="settings"
        flush
      >
        <ConnectionSettings
          {connection}
          {settings}
          libraries={visibleLibraries}
          {accountName}
          {providerName}
          {discovering}
          {signal}
          {onchecks}
        />
      </Tabs.Content>
      <Tabs.Content
        value="libraries"
        flush
      >
        <ConnectionLibraries
          connectionId={connection.id}
          {libraries}
          {discovering}
          oncancel={discovery?.id ? cancel : undefined}
          ondiscover={() => discover()}
          onsaved={(saved) => onlibraries(saved)}
        />
      </Tabs.Content>
    </Tabs.Root>
  </div>
</DirectoryRow>
