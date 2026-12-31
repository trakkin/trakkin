<script lang="ts">
import CircleCheck from "@lucide/svelte/icons/circle-check";
import Ellipsis from "@lucide/svelte/icons/ellipsis";
import ExternalLink from "@lucide/svelte/icons/external-link";
import KeyRound from "@lucide/svelte/icons/key-round";
import Pencil from "@lucide/svelte/icons/pencil";
import Save from "@lucide/svelte/icons/save";
import Server from "@lucide/svelte/icons/server";
import Trash from "@lucide/svelte/icons/trash";
import {
  Button,
  CopyButton,
  DropdownMenu,
  IconButton,
  LoadingState,
  Notice,
  Select,
  Spinner,
  Tabs,
  TextInput,
} from "@trakkin/svelte";
import { countLabel } from "@trakkin/svelte/format";
import { onDestroy, untrack } from "svelte";
import { getErrorMessage } from "#/lib/api/client.ts";
import {
  type Connection,
  type ConnectionDirectoryEntry,
  type ConnectionDiscovery,
  type ConnectionInspection,
  type ConnectionSource,
  DiscoveryFailure,
  waitForDiscovery,
} from "#/lib/api/connections.ts";
import {
  cancelSourceDiscovery,
  type ConnectionChecks as Checks,
  getCallbackEndpoint,
  getSourceDiscovery,
  inspectConnection,
  reconfigureConnection,
  profile as sourceProfile,
  startSourceDiscovery,
} from "#/lib/api/generated/client.ts";
import { latestRequest } from "#/lib/api/latest-request.ts";
import DirectoryRow from "#/lib/components/DirectoryRow.svelte";
import { iconImages } from "#/lib/presentation/artwork.ts";
import { connectionStatuses, connectionSummary } from "#/lib/presentation/connections.ts";
import { formatInstant } from "#/lib/presentation/format.ts";
import { sessionRequest } from "#/lib/state/session.ts";
import { authenticationSession } from "#/routes/integrations/connections/authentication.svelte.ts";
import ConnectionChecks from "#/routes/integrations/connections/ConnectionChecks.svelte";
import ConnectionSources from "#/routes/integrations/connections/ConnectionSources.svelte";
import { configurationInput, type FieldDrafts, inspectionDrafts } from "#/routes/integrations/connections/fields.ts";
import SchemaFields from "#/routes/integrations/connections/SchemaFields.svelte";

type Props = {
  connection: ConnectionDirectoryEntry;
  sources: ConnectionSource[];
  expanded: boolean;
  providerName?: string;
  ontoggle: () => void;
  onaction: (action: "rename" | "delete", trigger: HTMLElement) => void;
  onconfigured: (connection: Connection, failure?: DiscoveryFailure) => void;
  onchecks: (checks: Checks) => void;
  onsources: (sources: ConnectionSource[], discovered?: boolean) => void;
};

let { connection, sources, expanded, providerName, ontoggle, onaction, onconfigured, onchecks, onsources }: Props =
  $props();

let section = $state(untrack(() => (sources.length ? "libraries" : "settings")));
const detailsId = $props.id();
let actionTrigger = $state<HTMLButtonElement | null>(null);
let inspection = $state<ConnectionInspection>();
let methodKey = $state("");
let configuration = $state<FieldDrafts>({});
let configurationMissing = $state<string[]>([]);
let loading = $state(false);
let saving = $state(false);
let discovery = $state<{ id?: string }>();
const discovering = $derived(discovery !== undefined);
let error = $state("");
let settingsError = $state("");
const settingsRequest = latestRequest();
let callbackUrl = $state("");
let follow = $state<string | null>();
let configurationRevision = 0;
const controller = new AbortController();
const connectionSignal = AbortSignal.any([controller.signal, sessionRequest().signal]);
const libraries = $derived(expanded && section === "settings" && connection.status === "ready" ? sources : undefined);
$effect(() => {
  const candidates = libraries?.filter((source) => source.included && source.availability === "available") ?? [];
  const current = new AbortController();
  const signal = AbortSignal.any([current.signal, connectionSignal]);
  const id = untrack(() => connection.id);
  callbackUrl = "";
  follow = undefined;
  void (async () => {
    for (const source of candidates) {
      try {
        const profile = await sourceProfile(source.id, { signal });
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
  })();
  return () => current.abort();
});
const auth = authenticationSession({
  connectionId: untrack(() => connection.id),
  signal: connectionSignal,
  saving: () => saving,
  onMessage: (message) => (error = message),
  onComplete: () => discover(),
});
const authentication = $derived(auth.step);
let method = $derived(inspection?.authenticationMethods.find((candidate) => candidate.key === methodKey));
let accountName = $derived(authentication?.accounts[0]?.displayName ?? sources[0]?.accountDisplayName ?? "");
let setupPending = $derived(
  Boolean(
    inspection?.authenticationMethods.length &&
    !inspection.configuredSecretKeys.length &&
    authentication?.status !== "completed",
  ),
);
const summary = $derived(
  connectionSummary(
    connection,
    providerName,
    accountName,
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

async function refreshInspection(revision = configurationRevision) {
  const signal = settingsRequest.start(connectionSignal);
  if (signal.aborted) return;
  loading = true;
  settingsError = "";
  try {
    const next = await inspectConnection(connection.id, { signal });
    if (signal.aborted) return;
    inspection = next;
    if (revision === configurationRevision) configuration = inspectionDrafts(next);
    if (!next.authenticationMethods.some((method) => method.key === methodKey)) {
      methodKey = next.authenticationMethods[0]?.key ?? "";
    }
    return next;
  } catch (cause) {
    if (!signal.aborted) settingsError = getErrorMessage(cause, "Connection settings could not be loaded.");
  } finally {
    if (!signal.aborted) loading = false;
  }
}

async function load() {
  if (inspection || loading) return;
  const revision = configurationRevision;
  void refreshInspection(revision);
  try {
    const pending = await getSourceDiscovery(connection.id, { signal: connectionSignal });
    if (!connectionSignal.aborted && pending && !pending.terminal) void discover(revision, pending);
  } catch (cause) {
    report(cause);
  }
}

function updateConfiguration(key: string, value: string) {
  configurationRevision += 1;
  configuration = { ...configuration, [key]: value };
  configurationMissing = configurationMissing.filter((candidate) => candidate !== key);
}

function configurationInputs() {
  if (!inspection) return;
  const result = configurationInput(inspection, configuration);
  configurationMissing = result.missing;
  return result.value;
}

async function saveConfiguration() {
  if (!inspection || saving || auth.busy) return;
  error = "";
  try {
    const input = configurationInputs();
    if (!input) return;
    const revision = configurationRevision;
    saving = true;
    const updated = await reconfigureConnection(connection.id, input, { signal: connectionSignal });
    if (connectionSignal.aborted) return;
    auth.reset();
    onconfigured(updated);
    const next = await refreshInspection(revision);
    if (next && !setupPending && next.fieldProblems.length === 0) await discover(revision);
  } catch (cause) {
    report(cause);
  } finally {
    if (!connectionSignal.aborted) saving = false;
  }
}

function startAuthentication() {
  if (!method || !inspection) return;
  return auth.start(method.key, method.fields, async () => {
    if (!inspection) return false;
    if (!inspection.fields.length) return true;
    const input = configurationInputs();
    if (!input) return false;
    const revision = configurationRevision;
    const updated = await reconfigureConnection(connection.id, input, { signal: connectionSignal });
    if (connectionSignal.aborted) return false;
    onconfigured(updated);
    inspection = {
      ...inspection,
      configuredSecretKeys: [
        ...new Set([...inspection.configuredSecretKeys, ...input.secretPatches.map((patch) => patch.key)]),
      ],
    };
    if (revision === configurationRevision) {
      configuration = Object.fromEntries(
        Object.entries(configuration).filter(
          ([key]) => !inspection?.fields.some((field) => field.key === key && field.secret),
        ),
      );
    }
    return true;
  });
}

async function discover(revision = configurationRevision, current?: ConnectionDiscovery) {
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
    if (connectionSignal.aborted) return;
    if (cause instanceof DiscoveryFailure) onconfigured({ ...connection, status: "unavailable" }, cause);
    else report(cause);
    return;
  } finally {
    if (!connectionSignal.aborted) discovery = undefined;
  }
  await refreshInspection(revision);
}

function cancelDiscovery() {
  if (discovery?.id)
    void cancelSourceDiscovery(connection.id, discovery.id, { signal: connectionSignal }).catch(report);
}
</script>

<DirectoryRow
  inline
  name={connection.displayName}
  icon={Server}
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
        <DropdownMenu.Item onSelect={() => actionTrigger && onaction("rename", actionTrigger)}>
          <Pencil
            size={14}
            aria-hidden="true"
          />Rename
        </DropdownMenu.Item>
        <DropdownMenu.Item
          tone="danger"
          onSelect={() => actionTrigger && onaction("delete", actionTrigger)}
        >
          <Trash
            size={14}
            aria-hidden="true"
          />Disconnect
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
        {#if connection.retryAt}
          Trakkin will try again at {formatInstant(connection.retryAt)}.
        {/if}
        {#snippet actions()}
          {#if connection.retryAt}
            <Button
              size="sm"
              variant="ghost"
              disabled={saving || auth.busy}
              onclick={() => discover()}
            >
              Retry now
            </Button>
          {/if}
        {/snippet}
      </Notice>
    {/if}
    <Tabs.Root bind:value={section}>
      <div class="page-gutter border-t border-border-subtle">
        <Tabs.List aria-label={`${connection.displayName} sections`}>
          <Tabs.Trigger value="libraries">
            Libraries <span class="ml-1 font-mono text-meta text-text-muted">{sources.length}</span>
          </Tabs.Trigger>
          <Tabs.Trigger value="settings">Settings & account</Tabs.Trigger>
        </Tabs.List>
      </div>
      <Tabs.Content
        value="settings"
        flush
      >
        {#if settingsError}
          <Notice
            banner
            tone="warning"
          >
            {settingsError}
            {#snippet actions()}
              <Button
                size="sm"
                variant="ghost"
                onclick={() => void refreshInspection()}
              >
                Retry settings
              </Button>
            {/snippet}
          </Notice>
        {/if}
        {#if loading && !inspection}
          <LoadingState
            class="border-t border-border-subtle"
            label="Loading setup&hellip;"
          />
        {/if}
        {#if inspection?.fields.length}
          <section class="page-gutter border-t border-border-subtle py-3">
            <div class="flex flex-wrap items-center justify-between gap-3">
              <h3 class="text-label font-medium text-text-primary">Configuration</h3>
              {#if !setupPending}
                <Button
                  loading={saving}
                  disabled={auth.busy || loading}
                  onclick={saveConfiguration}
                  size="sm"
                  variant="ghost"
                  icon={Save}
                >
                  Save
                </Button>
              {/if}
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
          </section>
        {/if}
        {#if inspection}
          {#if connection.status !== "pending"}
            <ConnectionChecks
              {connection}
              {follow}
              signal={connectionSignal}
              onsaved={onchecks}
            />
          {/if}
          {#if callbackUrl}<section
              aria-label="Provider callbacks"
              class="page-gutter border-t border-border-subtle py-3"
            >
              <h3 class="text-label font-medium text-text-primary">Provider callbacks</h3>
              <p class="mt-1 text-label text-text-muted">
                Add this private URL to your provider's webhooks to receive library changes, whatever you choose above.
                Check the URL again if you change accounts or select different libraries.
              </p>
              <div class="mt-3 flex items-center gap-2">
                <TextInput
                  class="min-w-0 flex-1 font-mono text-meta"
                  aria-label="Provider callback URL"
                  readonly
                  value={callbackUrl}
                />
                <CopyButton
                  iconOnly
                  label="Copy callback URL"
                  value={callbackUrl}
                />
              </div>
            </section>{/if}
          <section class="page-gutter border-t border-border-subtle py-3">
            <h3 class="text-label font-medium text-text-primary">Authentication</h3>
            {#if authentication?.status === "completed"}
              <div class="mt-3 flex flex-wrap items-center justify-between gap-3">
                <p class="flex min-w-0 items-center gap-2 text-label text-text-secondary">
                  <CircleCheck
                    aria-hidden="true"
                    class="shrink-0 text-success"
                    size={16}
                  /><span class="wrap-anywhere">Connected as {accountName || "provider account"}</span>
                </p>
                <Button
                  disabled={auth.busy || saving || discovering}
                  onclick={auth.reset}
                  size="sm"
                  variant="ghost"
                >
                  Sign in again
                </Button>
              </div>
            {:else if authentication && ["cancelled", "expired", "unsupported"].includes(authentication.status)}
              <div class="mt-3 flex flex-wrap items-center justify-between gap-3">
                <p class="min-w-0 flex-[1_1_16rem] text-label text-text-muted">
                  {authentication.status === "unsupported"
                    ? "This version of Trakkin can't complete the provider's sign-in request. Try another method or update Trakkin."
                    : `Authentication ${authentication.status}.`}
                </p>
                <Button
                  onclick={auth.reset}
                  size="sm"
                >
                  {authentication.status === "unsupported" ? "Back to sign-in" : "Try again"}
                </Button>
              </div>
            {:else if authentication}
              <div class="mt-4 grid gap-4">
                {#if authentication.prompt?.message}
                  <p class="text-label text-text-secondary">{authentication.prompt.message}</p>
                {/if}
                {#if authentication.prompt?.verificationUrl || authentication.prompt?.userCode}
                  <div class="flex flex-wrap items-center gap-2">
                    {#if authentication.prompt?.verificationUrl}
                      <Button
                        variant="primary"
                        icon={ExternalLink}
                        href={authentication.prompt.verificationUrl}
                        rel="noreferrer"
                        target="_blank"
                      >
                        Open {providerName || "provider"}
                      </Button>
                    {/if}
                    {#if authentication.prompt?.userCode}
                      <code
                        class="rounded-md border border-border-subtle bg-black/15 px-2.5 py-1.5 font-mono text-label text-text-primary"
                      >
                        {authentication.prompt.userCode}
                      </code>
                      <CopyButton
                        value={authentication.prompt.userCode}
                        label="Copy sign-in code"
                      />
                    {/if}
                  </div>
                {/if}
                <SchemaFields
                  drafts={auth.drafts}
                  fields={authentication.prompt?.fields ?? []}
                  id={`${connection.id}-authentication`}
                  missing={auth.missing}
                  onupdate={auth.update}
                />
                <div class="flex gap-2">
                  <Button
                    disabled={auth.busy}
                    onclick={() => auth.advance()}
                    size="sm"
                  >
                    {#if auth.busy || authentication.status === "waiting"}
                      <Spinner size={13} />
                    {/if}
                    {authentication.prompt?.fields.length ? "Continue" : "Check sign-in"}
                  </Button>
                  <Button
                    disabled={auth.cancelling}
                    onclick={auth.cancel}
                    size="sm"
                    variant="ghost"
                  >
                    {auth.cancelling ? "Cancelling\u2026" : "Cancel"}
                  </Button>
                </div>
              </div>
            {:else if inspection.authenticationMethods.length === 0}
              <p class="mt-3 text-label text-text-muted">This provider has no separate sign-in step.</p>
            {:else if method}
              <div class="mt-4 grid gap-4">
                {#if inspection.authenticationMethods.length > 1}
                  <Select
                    ariaLabel="Authentication method"
                    disabled={auth.busy}
                    items={inspection.authenticationMethods.map((method) => ({
                      value: method.key,
                      label: method.displayName,
                    }))}
                    onValueChange={(value) => {
                      methodKey = value;
                      auth.resetDrafts();
                    }}
                    triggerClass="w-full sm:w-64"
                    value={methodKey}
                  />
                {/if}
                <SchemaFields
                  drafts={auth.drafts}
                  fields={method.fields}
                  id={`${connection.id}-authentication`}
                  missing={auth.missing}
                  onupdate={auth.update}
                />
                <Button
                  class="w-fit"
                  loading={auth.busy}
                  disabled={saving || loading}
                  onclick={startAuthentication}
                  size="sm"
                  icon={KeyRound}
                >
                  Connect
                </Button>
              </div>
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
