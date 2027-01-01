<script lang="ts">
import { goto } from "$app/navigation";
import { page } from "$app/state";
import Cable from "@lucide/svelte/icons/cable";
import Plus from "@lucide/svelte/icons/plus";
import {
  Button,
  EmptyState,
  LoadingState,
  NoResults,
  Notice,
  SearchToolbar,
  Select,
  UnavailableState,
} from "@trakkin/svelte";
import { poll } from "@trakkin/svelte/polling";
import { onDestroy, onMount, tick } from "svelte";
import { getErrorMessage } from "#/lib/api/client.ts";
import type {
  Connection,
  ConnectionDirectoryEntry,
  ConnectionSource,
  DiscoveryFailure,
} from "#/lib/api/connections.ts";
import { listConnections, renameConnection } from "#/lib/api/generated/client.ts";
import { integrations } from "#/lib/components/layout/navigation.ts";
import SectionFrame from "#/lib/components/layout/SectionFrame.svelte";
import NameDrawer from "#/lib/components/NameDrawer.svelte";
import { connectionStatuses } from "#/lib/presentation/connections.ts";
import { focusReturn } from "#/lib/state/focus.ts";
import ConnectionCreation from "#/routes/integrations/connections/ConnectionCreation.svelte";
import ConnectionDeletion from "#/routes/integrations/connections/ConnectionDeletion.svelte";
import ConnectionRow from "#/routes/integrations/connections/ConnectionRow.svelte";

const statuses = [
  { value: "all", label: "All connections" },
  ...Object.entries(connectionStatuses).map(([value, { label }]) => ({ value, label })),
];
const lifetime = new AbortController();
const focus = focusReturn("new-connection");
let entries = $state<ConnectionDirectoryEntry[]>([]);
let loading = $state(true);
let loaded = $state(false);
let error = $state("");
let search = $state("");
let statusFilter = $state("all");
let expandedId = $state("");
let renaming = $state<Connection>();
let deleting = $state<Connection | null>(null);
/** Increased by every local change, so that an answer from before it isn't shown. */
let revision = 0;
const composerOpen = $derived(page.url.searchParams.get("create") === "1");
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

const reload = poll<boolean>(load, () => (entries.some(({ status }) => status === "unavailable") ? 8_000 : 30_000), {
  immediate: false,
});

onMount(() => void reload(true));

onDestroy(() => lifetime.abort());

async function load(signal: AbortSignal, manual = false) {
  if (!manual && !loading && (renaming || deleting || composerOpen)) return;
  const current = revision;
  if (manual) loading = true;
  try {
    const next = await listConnections({ signal });
    if (signal.aborted) return;
    if (current === revision) entries = unchanged(next);
    loaded = true;
    error = "";
  } catch (cause) {
    if (signal.aborted) return;
    if (!manual) throw cause;
    error = getErrorMessage(cause, "Couldn't load connections.");
  } finally {
    if (!signal.aborted) loading = false;
  }
}

/** Keeps the entries that are the same, so that open rows don't load their settings again. */
function unchanged(next: ConnectionDirectoryEntry[]) {
  const existing = new Map(entries.map((entry) => [entry.id, entry]));
  return next.map((entry) => {
    const previous = existing.get(entry.id);
    return previous && JSON.stringify(previous) === JSON.stringify(entry) ? previous : entry;
  });
}

function clearFilters() {
  search = "";
  statusFilter = "all";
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
  document.getElementById("new-connection")?.focus();
}

function created(connection: ConnectionDirectoryEntry, reveal: boolean) {
  revision++;
  entries = [...entries.filter((entry) => entry.id !== connection.id), connection];
  if (!reveal) return;
  expandedId = connection.id;
  clearFilters();
  void closeComposer();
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

function updateSources(id: string, sources: ConnectionSource[], discovered = false) {
  updateEntry(id, (entry) => ({ ...entry, sources, status: discovered ? "ready" : entry.status }));
  if (discovered) void reload(true);
}

function act(connection: Connection, action: "rename" | "delete", trigger: HTMLElement | null) {
  focus.remember(trigger);
  if (action === "rename") renaming = connection;
  else deleting = connection;
}

async function rename(displayName: string) {
  if (!renaming) return;
  const { signal } = lifetime;
  const updated = await renameConnection(renaming.id, { displayName }, { signal });
  if (!signal.aborted) updateEntry(updated.id, (entry) => ({ ...entry, displayName: updated.displayName }));
}

function deleted(id: string, forget: boolean) {
  revision++;
  if (forget) entries = entries.filter((entry) => entry.id !== id);
  else void reload(true);
  if (expandedId === id) expandedId = "";
}
</script>

<SectionFrame
  section={integrations}
  refresh={{ label: "Refresh connections", loading, onclick: () => void reload(true) }}
>
  {#if !loaded && error}
    <UnavailableState
      title="Connections unavailable"
      description={error}
      onretry={() => void reload(true)}
    />
  {:else if !loaded}
    <LoadingState label="Loading connections&hellip;" />
  {:else}
    <SearchToolbar
      label="Connection filters"
      searchLabel="Search connections"
      bind:value={search}
    >
      {#snippet filters()}
        <Select
          ariaLabel="Connection status"
          items={statuses}
          bind:value={statusFilter}
          class="min-w-0 flex-1 sm:w-40 sm:flex-none"
        />
      {/snippet}
      {#snippet actions()}
        <Button
          id="new-connection"
          variant="primary"
          class="max-[22.5rem]:[&>svg]:hidden"
          aria-expanded={composerOpen}
          aria-controls="connection-composer"
          icon={Plus}
          onclick={() => (composerOpen ? void closeComposer() : openComposer())}
        >
          New connection
        </Button>
      {/snippet}
    </SearchToolbar>
    {#if error}<Notice banner>{error}</Notice>{/if}
    <ConnectionCreation
      open={composerOpen}
      selectedProvider={page.url.searchParams.get("provider") ?? ""}
      oncreated={created}
      onclose={closeComposer}
    />
    {#if visibleEntries.length}
      <ul
        aria-label="Connections"
        class="min-h-0 flex-1 divide-y divide-border-subtle overflow-y-auto"
      >
        {#each visibleEntries as entry (entry.id)}
          <ConnectionRow
            connection={entry}
            expanded={expandedId === entry.id}
            ontoggle={() => (expandedId = expandedId === entry.id ? "" : entry.id)}
            onaction={(action, trigger) => act(entry, action, trigger)}
            onconfigured={configured}
            onchecks={(checks) => updateEntry(entry.id, (entry) => ({ ...entry, checks }))}
            onsources={(sources, discovered) => updateSources(entry.id, sources, discovered)}
          />
        {/each}
      </ul>
    {:else if entries.length}
      <NoResults
        fill
        title="No matching connections"
        onclear={clearFilters}
      />
    {:else if !composerOpen}
      <EmptyState
        fill
        icon={Cable}
        title="No connections"
        description="Create a connection to sign in to a service and choose your libraries."
      >
        {#snippet actions()}
          <Button
            size="sm"
            icon={Plus}
            onclick={openComposer}
          >
            New connection
          </Button>
        {/snippet}
      </EmptyState>
    {/if}
  {/if}
</SectionFrame>

<NameDrawer
  open={!!renaming}
  title="Rename connection"
  closeLabel="Close connection editor"
  initialName={renaming?.displayName}
  onsave={rename}
  onclose={() => (renaming = undefined)}
  onrestorefocus={focus.restore}
/>
<ConnectionDeletion
  connection={deleting}
  onclose={() => (deleting = null)}
  ondeleted={deleted}
  onrestorefocus={focus.restore}
/>
