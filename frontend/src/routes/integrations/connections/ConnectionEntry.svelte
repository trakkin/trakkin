<script lang="ts">
import { getErrorMessage } from "$/lib/api/client";
import {
  type Connection,
  type ConnectionDiscovery,
  type ConnectionInspection,
  type ConnectionSource,
  waitForDiscovery,
} from "$/lib/api/connections";
import {
  cancelSourceDiscovery,
  getSourceDiscovery,
  inspectConnection,
  reconfigureConnection,
  startSourceDiscovery,
} from "$/lib/api/generated/client";
import { latestRequest } from "$/lib/api/latest-request";
import DirectoryRow from "$/lib/components/DirectoryRow.svelte";
import { connectionStatuses, connectionSummary } from "$/lib/presentation/connections";
import { countLabel } from "$/lib/presentation/format";
import ConnectionSources from "$/routes/integrations/connections/ConnectionSources.svelte";
import { configurationInput, type FieldDrafts, inspectionDrafts } from "$/routes/integrations/connections/fields";
import SchemaFields from "$/routes/integrations/connections/SchemaFields.svelte";
import { Pencil, Save, Server, Trash } from "@lucide/svelte";
import { Button, IconButton, LoadingState, Notice, Tabs } from "@trakkin/svelte";
import { onDestroy, untrack } from "svelte";

type Props = {
  connection: Connection;
  sources: ConnectionSource[];
  expanded: boolean;
  ontoggle: () => void;
  onrename: (trigger: HTMLElement) => void;
  onremove: () => Promise<void>;
  onconfigured: (connection: Connection) => void;
  onsources: (sources: ConnectionSource[], discovered?: boolean) => void;
};

let { connection, sources, expanded, ontoggle, onrename, onremove, onconfigured, onsources }: Props = $props();

let section = $state(untrack(() => (sources.length ? "libraries" : "settings")));
const detailsId = $props.id();
let inspection = $state<ConnectionInspection>();
let configuration = $state<FieldDrafts>({});
let configurationMissing = $state<string[]>([]);
let loading = $state(false);
let saving = $state(false);
let discovery = $state<{ id?: string }>();
const discovering = $derived(discovery !== undefined);
let error = $state("");
let settingsError = $state("");
const settingsRequest = latestRequest();
const controller = new AbortController();
const connectionSignal = controller.signal;
const summary = $derived(
  connectionSummary(
    connection,
    sources[0]?.accountDisplayName ?? "",
    sources.length ? countLabel(sources.length, "library", "libraries") : "",
  ),
);

$effect(() => {
  if (expanded)
    untrack(() => {
      void load();
    });
});
onDestroy(() => controller.abort());

function report(cause: unknown) {
  if (!connectionSignal.aborted) error = getErrorMessage(cause, "The connection operation failed");
}

async function refreshInspection() {
  const signal = settingsRequest.start(connectionSignal);
  if (signal.aborted) return;
  loading = true;
  settingsError = "";
  try {
    const next = await inspectConnection(connection.id, { signal });
    if (signal.aborted) return;
    inspection = next;
    configuration = inspectionDrafts(next);
    return next;
  } catch (cause) {
    if (!signal.aborted) settingsError = getErrorMessage(cause, "Connection settings could not be loaded.");
  } finally {
    if (!signal.aborted) loading = false;
  }
}

async function load() {
  if (inspection || loading) return;
  void refreshInspection();
  try {
    const pending = await getSourceDiscovery(connection.id, { signal: connectionSignal });
    if (!connectionSignal.aborted && pending && !pending.terminal) void discover(pending);
  } catch (cause) {
    report(cause);
  }
}

function updateConfiguration(key: string, value: string) {
  configuration = { ...configuration, [key]: value };
  configurationMissing = configurationMissing.filter((candidate) => candidate !== key);
}

async function saveConfiguration() {
  if (!inspection || saving) return;
  error = "";
  try {
    const { missing, value } = configurationInput(inspection, configuration);
    configurationMissing = missing;
    if (!value) return;
    saving = true;
    const updated = await reconfigureConnection(connection.id, value, { signal: connectionSignal });
    if (connectionSignal.aborted) return;
    onconfigured(updated);
    const next = await refreshInspection();
    if (next && next.fieldProblems.length === 0) await discover();
  } catch (cause) {
    report(cause);
  } finally {
    if (!connectionSignal.aborted) saving = false;
  }
}

async function discover(current?: ConnectionDiscovery) {
  if (discovery) return;
  discovery = {};
  error = "";
  try {
    const started = current ?? (await startSourceDiscovery(connection.id, { signal: connectionSignal }));
    if (connectionSignal.aborted) return;
    if (!started.terminal) discovery.id = started.id;
    const next = await waitForDiscovery(connection.id, started, connectionSignal);
    if (connectionSignal.aborted) return;
    onsources(next, true);
  } catch (cause) {
    report(cause);
    return;
  } finally {
    if (!connectionSignal.aborted) discovery = undefined;
  }
  await refreshInspection();
}

function cancelDiscovery() {
  if (discovery?.id)
    void cancelSourceDiscovery(connection.id, discovery.id, { signal: connectionSignal }).catch(report);
}
</script>

<DirectoryRow
  name={connection.displayName}
  icon={Server}
  status={connectionStatuses[connection.status]}
  disclosure={{ expanded, controls: detailsId, toggle: ontoggle }}
>
  {#snippet metadata()}
    <span
      class="truncate"
      title={summary}>{summary}</span
    >
  {/snippet}
  {#snippet actions()}
    <IconButton
      size="sm"
      label={`Rename ${connection.displayName}`}
      title="Rename connection"
      aria-haspopup="dialog"
      onclick={(event: MouseEvent & { currentTarget: HTMLButtonElement }) => onrename(event.currentTarget)}
      icon={Pencil}
    />
    <IconButton
      size="sm"
      label={`Remove ${connection.displayName}`}
      title="Remove connection"
      variant="danger"
      onclick={() => void onremove().catch(report)}
      icon={Trash}
    />
  {/snippet}
  {#if error}
    <Notice
      banner
      dismiss={{ label: "Dismiss error", onclick: () => (error = "") }}>{error}</Notice
    >
  {/if}
  <div
    id={detailsId}
    hidden={!expanded}
    class="bg-surface-panel/50"
  >
    <Tabs.Root bind:value={section}>
      <div class="page-gutter border-t border-border-subtle">
        <Tabs.List aria-label={`${connection.displayName} sections`}>
          <Tabs.Trigger value="libraries"
            >Libraries <span class="ml-1 font-mono text-meta text-text-muted">{sources.length}</span></Tabs.Trigger
          >
          <Tabs.Trigger value="settings">Settings</Tabs.Trigger>
        </Tabs.List>
      </div>
      <Tabs.Content
        value="settings"
        flush
      >
        {#if settingsError}
          <div
            class="page-gutter flex items-center justify-between gap-3 border-t border-border-subtle py-3"
            role="status"
          >
            <p class="text-label text-warning">{settingsError}</p>
            <Button
              size="sm"
              onclick={() => void refreshInspection()}>Retry settings</Button
            >
          </div>
        {/if}
        {#if loading && !inspection}
          <LoadingState
            class="border-t border-border-subtle"
            label="Loading setup&hellip;"
          />
        {/if}
        {#if inspection}
          <section class="page-gutter border-t border-border-subtle py-3">
            <div class="flex flex-wrap items-center justify-between gap-3">
              <h3 class="text-label font-medium text-text-primary">Configuration</h3>
              <Button
                loading={saving}
                disabled={loading}
                onclick={saveConfiguration}
                size="sm"
                variant="ghost"
                icon={Save}
              >
                Save
              </Button>
            </div>
            <div class="mt-4">
              <SchemaFields
                drafts={configuration}
                fields={inspection.fields}
                id={`${connection.id}-configuration`}
                missing={configurationMissing}
                onupdate={updateConfiguration}
                savedSecrets={inspection.configuredSecretKeys}
              />
            </div>
            {#if inspection.fields.length === 0}
              <p class="mt-3 text-label text-text-muted">This provider has no configurable fields.</p>
            {/if}
          </section>
        {/if}
      </Tabs.Content>
      <Tabs.Content
        value="libraries"
        flush
      >
        <ConnectionSources
          connectionId={connection.id}
          {sources}
          {discovering}
          oncancel={discovery?.id ? cancelDiscovery : undefined}
          ondiscover={() => discover()}
          onsaved={(next) => onsources(next)}
        />
      </Tabs.Content>
    </Tabs.Root>
  </div>
</DirectoryRow>
