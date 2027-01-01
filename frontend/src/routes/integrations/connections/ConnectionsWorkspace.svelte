<script lang="ts">
import { goto } from "$app/navigation";
import { page } from "$app/state";
import Plus from "@lucide/svelte/icons/plus";
import Server from "@lucide/svelte/icons/server";
import { Button, EmptyState, LoadingState, NoResults, SearchToolbar, Select, UnavailableState } from "@trakkin/svelte";
import { refreshWhileVisible } from "@trakkin/svelte/polling";
import { onDestroy, onMount, tick } from "svelte";
import { getErrorMessage } from "#/lib/api/client.ts";
import {
  type Connection,
  type ConnectionDirectoryEntry,
  type ConnectionSource,
  type DiscoveryFailure,
} from "#/lib/api/connections.ts";
import { listConnections, renameConnection } from "#/lib/api/generated/client.ts";
import NameDrawer from "#/lib/components/NameDrawer.svelte";
import { connectionStatuses } from "#/lib/presentation/connections.ts";
import ConnectionCreation from "#/routes/integrations/connections/ConnectionCreation.svelte";
import ConnectionDeletion from "#/routes/integrations/connections/ConnectionDeletion.svelte";
import ConnectionEntry from "#/routes/integrations/connections/ConnectionEntry.svelte";

type Props = { onLoadingChange?: (loading: boolean) => void };

let { onLoadingChange }: Props = $props();

let entries = $state<ConnectionDirectoryEntry[]>([]);
let expandedId = $state("");
let renaming = $state<Connection>();
let deleting = $state<Connection | null>(null);
let actionTrigger: HTMLElement | null = null;
let loading = $state(true);
let loaded = $state(false);
const composerOpen = $derived(page.url.searchParams.get("create") === "1");
let error = $state("");
let search = $state("");
let statusFilter = $state("all");
const statusItems = [
  { value: "all", label: "All connections" },
  ...Object.entries(connectionStatuses).map(([value, { label }]) => ({ value, label })),
];
const needle = $derived(search.trim().toLowerCase());
const visibleEntries = $derived(
  entries.filter(
    ({ displayName, providerId, providerName, status, sources }) =>
      (statusFilter === "all" || status === statusFilter) &&
      `${displayName} ${providerId} ${providerName ?? ""} ${sources.flatMap((source) => [source.accountDisplayName, source.displayName]).join(" ")}`
        .toLowerCase()
        .includes(needle),
  ),
);
$effect(() => onLoadingChange?.(loading));
export async function refresh() {
  await loadDirectory();
}
let sequence = 0;
let revision = 0;
const controller = new AbortController();

onMount(() => {
  void loadDirectory();
  refreshWhileVisible(
    controller.signal,
    () => (entries.some((entry) => entry.status === "unavailable") ? 8_000 : 30_000),
    async (signal) => {
      if (loading || renaming || deleting || composerOpen) return;
      const snapshot = revision;
      const current = sequence;
      const next = await listConnections({ signal });
      if (signal.aborted || snapshot !== revision || current !== sequence) return;
      const existing = new Map(entries.map((entry) => [entry.id, entry]));
      entries = next.map((entry) => {
        const previous = existing.get(entry.id);
        return previous && JSON.stringify(previous) === JSON.stringify(entry) ? previous : entry;
      });
      loaded = true;
      error = "";
    },
  );
});
onDestroy(() => {
  sequence++;
  controller.abort();
});

async function loadDirectory() {
  const current = ++sequence;
  const snapshotRevision = revision;
  loading = true;
  error = "";
  try {
    const nextEntries = await listConnections({ signal: controller.signal });
    if (controller.signal.aborted || current !== sequence) return;
    if (snapshotRevision === revision) entries = nextEntries;
    loaded = true;
  } catch (cause) {
    if (!controller.signal.aborted && current === sequence)
      error = getErrorMessage(cause, "Couldn't load connections.");
  } finally {
    if (!controller.signal.aborted && current === sequence) loading = false;
  }
}

function openComposer() {
  const url = new URL(page.url.href);
  url.searchParams.set("create", "1");
  void goto(url, { reset: false });
}

async function closeComposer() {
  const url = new URL(page.url.href);
  url.searchParams.delete("create");
  url.searchParams.delete("provider");
  await goto(url, { replace: true, reset: false });
  await tick();
  document.getElementById("connections-composer-toggle")?.focus();
}

function created(connection: ConnectionDirectoryEntry, reveal: boolean) {
  revision++;
  entries = [...entries.filter((entry) => entry.id !== connection.id), connection];
  if (reveal) {
    expandedId = connection.id;
    search = "";
    statusFilter = "all";
    closeComposer();
  }
}

function updateEntry(id: string, update: (entry: ConnectionDirectoryEntry) => ConnectionDirectoryEntry) {
  revision++;
  entries = entries.map((entry) => (entry.id === id ? update(entry) : entry));
}

function configured({ id, status }: Connection, failure?: DiscoveryFailure) {
  updateEntry(id, (entry) => ({
    ...entry,
    status,
    discoveryError: failure?.message,
    retryAt: failure?.discovery.retryAt,
  }));
}

async function rename(displayName: string) {
  if (!renaming) return;
  const { signal } = controller;
  const updated = await renameConnection(renaming.id, { displayName }, { signal });
  if (!signal.aborted) updateEntry(updated.id, (entry) => ({ ...entry, displayName: updated.displayName }));
}

function deleted(id: string, forget: boolean) {
  revision++;
  if (forget) entries = entries.filter((entry) => entry.id !== id);
  else void refresh();
  if (expandedId === id) expandedId = "";
}

function updateSources(id: string, sources: ConnectionSource[], discovered = false) {
  updateEntry(id, (entry) => ({ ...entry, sources, status: discovered ? "ready" : entry.status }));
  if (discovered) void refresh();
}

function restoreActionFocus() {
  const target = actionTrigger?.isConnected ? actionTrigger : document.getElementById("connections-composer-toggle");
  target?.focus();
}

function entryAction(connection: Connection, action: "rename" | "delete", trigger: HTMLElement) {
  actionTrigger = trigger;
  if (action === "rename") renaming = connection;
  else deleting = connection;
}
</script>

<div class="flex h-full min-h-0 flex-col">
  {#if loaded}
    <SearchToolbar
      label="Connection filters"
      searchLabel="Search connections"
      bind:value={search}
    >
      {#snippet filters()}
        <Select
          ariaLabel="Connection status"
          items={statusItems}
          bind:value={statusFilter}
          class="min-w-0 flex-1 sm:w-40 sm:flex-none"
        />
      {/snippet}
      {#snippet actions()}
        <Button
          id="connections-composer-toggle"
          class="max-[22.5rem]:[&>svg]:hidden"
          onclick={() => {
            if (composerOpen) closeComposer();
            else openComposer();
          }}
          aria-expanded={composerOpen}
          aria-controls="connection-composer"
          icon={Plus}
        >
          New connection
        </Button>
      {/snippet}
    </SearchToolbar>
  {/if}
  {#if loaded}
    <ConnectionCreation
      open={composerOpen}
      selectedProvider={page.url.searchParams.get("provider") ?? ""}
      oncreated={created}
      onclose={closeComposer}
    />
  {/if}
  <div class="min-h-0 flex-1 overflow-auto">
    <div class="w-full">
      {#if error}
        <UnavailableState
          title="Connections unavailable"
          description={error}
          onretry={loadDirectory}
        />
      {/if}
      {#if loading && !loaded}
        <LoadingState label="Loading connections&hellip;" />
      {:else if loaded && entries.length === 0 && !composerOpen && !error}
        <EmptyState
          icon={Server}
          title="No connections"
          description="Create a connection to sign in to a service and choose your libraries."
        >
          {#snippet actions()}
            <Button
              onclick={openComposer}
              size="sm"
              icon={Plus}
            >
              New connection
            </Button>
          {/snippet}
        </EmptyState>
      {:else if loaded}
        {#if !visibleEntries.length && entries.length}
          <NoResults
            title="No matching connections"
            onclear={() => {
              search = "";
              statusFilter = "all";
            }}
          />
        {/if}
        <ul
          aria-label="Connections"
          class="divide-y divide-border-subtle"
        >
          {#each visibleEntries as entry (entry.id)}
            <ConnectionEntry
              connection={entry}
              providerName={entry.providerName?.trim() || undefined}
              expanded={expandedId === entry.id}
              sources={entry.sources}
              ontoggle={() => (expandedId = expandedId === entry.id ? "" : entry.id)}
              onaction={(action, trigger) => entryAction(entry, action, trigger)}
              onconfigured={configured}
              onchecks={(checks) => updateEntry(entry.id, (entry) => ({ ...entry, checks }))}
              onsources={(sources, discovered) => updateSources(entry.id, sources, discovered)}
            />
          {/each}
        </ul>
      {/if}
    </div>
  </div>
</div>
<NameDrawer
  open={!!renaming}
  title="Rename connection"
  closeLabel="Close connection editor"
  saveLabel="Save connection name"
  initialName={renaming?.displayName}
  onsave={rename}
  onclose={() => (renaming = undefined)}
  onrestorefocus={restoreActionFocus}
/>
<ConnectionDeletion
  connection={deleting}
  onclose={() => (deleting = null)}
  ondeleted={deleted}
  onrestorefocus={restoreActionFocus}
/>
