<script lang="ts">
import { goto } from "$app/navigation";
import { page } from "$app/state";
import ArrowLeft from "@lucide/svelte/icons/arrow-left";
import { AlertDialog, Button, Notice, PageFrame, Tabs, UnavailableState } from "@trakkin/svelte";
import { refreshWhileVisible } from "@trakkin/svelte/polling";
import { onDestroy, untrack } from "svelte";
import { ApiRequestError, getErrorMessage } from "#/lib/api/client.ts";
import * as Api from "#/lib/api/generated/client.ts";
import { latestRequest } from "#/lib/api/latest-request.ts";
import { loadSourceDirectory, type SourceDirectory } from "#/lib/api/source-directory.ts";
import { sessionRequest } from "#/lib/state/session.ts";
import { onCreateAction } from "#/lib/utils/create-action.svelte.ts";
import FindingsPanel from "#/routes/synchronization/FindingsPanel.svelte";
import PolicyOverview from "#/routes/synchronization/PolicyOverview.svelte";
import RuleEditor from "#/routes/synchronization/RuleEditor.svelte";
import RunDialog from "#/routes/synchronization/RunDialog.svelte";
import RunHistory from "#/routes/synchronization/RunHistory.svelte";

type Editor = { policy?: Api.Policy; draft?: Api.PolicyDraft };

let directory = $state<SourceDirectory>({ sources: [], unavailable: [] });
let policies = $state<Api.Policy[]>([]);
let editor = $state<Editor>();
let form = $state<{ cancel: () => void }>();
let detail = $state<Api.RunDetail>();
let loading = $state(true);
let setupError = $state("");
let loadingRun = $state(false);
let error = $state("");
let revision = $state(0);
let starting = $state<{ id: string; preview: boolean }>();
let removal = $state<Api.Policy>();
let deleting = $state(false);
let deleteError = $state("");
let deleteTrigger: HTMLElement | undefined;
const section = $derived(page.url.searchParams.get("tab") === "findings" ? "findings" : "runs");
const runParam = $derived(page.url.searchParams.get("run"));
const detailsRequest = latestRequest();

onCreateAction(
  () => !loading && !setupError,
  () => (editor = {}),
);

function refresh() {
  error = "";
  revision++;
}

function changeSection(value: string) {
  const url = new URL(page.url.href);
  if (value === "findings") url.searchParams.set("tab", "findings");
  else url.searchParams.delete("tab");
  void goto(url, { reset: false });
}

async function edit(policy: Api.Policy) {
  if (detail || loadingRun) await closeRun();
  editor = { policy, draft: policy.draft };
}

function duplicate(policy: Api.Policy) {
  const name = Array.from(`Copy of ${policy.draft.name}`).slice(0, 160).join("");
  editor = { draft: { ...policy.draft, name, enabled: false } };
}

$effect(() => {
  void revision;
  const request = new AbortController();
  const signal = AbortSignal.any([request.signal, sessionRequest().signal]);
  loading = true;
  setupError = "";
  void Promise.all([loadSourceDirectory(signal), Api.policies({ signal })])
    .then(([sources, available]) => {
      if (!signal.aborted) {
        directory = sources;
        policies = available;
      }
    })
    .catch((cause) => {
      if (!signal.aborted) setupError = getErrorMessage(cause, "Synchronization could not be loaded.");
    })
    .finally(() => {
      if (!signal.aborted) loading = false;
    });
  refreshWhileVisible(
    signal,
    () => 30_000,
    async (signal) => {
      if (loading || editor || removal || starting) return;
      const [sources, available] = await Promise.all([loadSourceDirectory(signal), Api.policies({ signal })]);
      if (!signal.aborted && !editor) {
        directory = sources;
        policies = available;
        setupError = "";
      }
    },
  );
  return () => request.abort();
});

$effect(() => {
  const run = runParam;
  if (run) untrack(() => void open(run));
});
onDestroy(detailsRequest.cancel);

async function save(draft: Api.PolicyDraft) {
  const current = editor;
  const { signal } = sessionRequest();
  if (current?.policy)
    await Api.updatePolicy(current.policy.id, { policy: draft, revision: current.policy.revision }, { signal });
  else await Api.createPolicy(draft, { signal });
  if (!signal.aborted && editor === current) {
    editor = undefined;
    revision++;
  }
}

function confirmRemove(policy: Api.Policy, trigger: HTMLElement) {
  deleteTrigger = trigger;
  deleteError = "";
  removal = policy;
}

async function remove() {
  if (!removal || deleting) return;
  const { id } = removal;
  const { signal } = sessionRequest();
  deleting = true;
  deleteError = "";
  try {
    await Api.removePolicy(id, { signal });
    if (signal.aborted) return;
    policies = policies.filter((policy) => policy.id !== id);
    removal = undefined;
    refresh();
  } catch (cause) {
    if (!signal.aborted) deleteError = getErrorMessage(cause, "Could not delete the policy.");
  } finally {
    if (!signal.aborted) deleting = false;
  }
}

async function start(policy: Api.Policy, preview: boolean) {
  const { signal } = sessionRequest();
  starting = { id: policy.id, preview };
  error = "";
  try {
    const result = await Api.start(policy.id, { preview }, { signal }).catch(async (cause: unknown) => {
      if (!(cause instanceof ApiRequestError) || cause.code !== "synchronization_changed") throw cause;
      const available = await Api.policies({ signal });
      const active = available.find(({ id }) => id === policy.id)?.activeRun;
      if (!active) throw cause;
      return Api.run(active.id, { signal });
    });
    if (signal.aborted) return;
    detailsRequest.cancel();
    loadingRun = false;
    detail = result;
    revision++;
  } catch (cause) {
    if (!signal.aborted) error = getErrorMessage(cause, "Could not start the run.");
  } finally {
    if (!signal.aborted) starting = undefined;
  }
}

async function open(id: string) {
  const signal = detailsRequest.start(sessionRequest().signal);
  error = "";
  loadingRun = true;
  detail = undefined;
  try {
    const result = await Api.run(id, { signal });
    if (signal.aborted) return;
    detail = result;
    const active = policies.find((policy) => policy.id === result.run.policyId)?.activeRun;
    if (active?.id === id && active.status !== result.run.status) revision++;
  } catch (cause) {
    if (!signal.aborted) error = getErrorMessage(cause, "Could not open the run.");
  } finally {
    if (!signal.aborted) loadingRun = false;
  }
}

async function closeRun() {
  detailsRequest.cancel();
  loadingRun = false;
  detail = undefined;
  if (page.url.searchParams.has("run")) {
    const url = new URL(page.url.href);
    url.searchParams.delete("run");
    await goto(url, { replace: true, reset: false });
  }
}
</script>

<PageFrame
  title={editor ? (editor.policy ? "Edit policy" : "Create policy") : "Synchronization"}
  documentTitle="Synchronization"
  refresh={editor ? undefined : { label: "Refresh synchronization", busy: loading, onclick: refresh }}
>
  {#snippet actions()}
    {#if editor}<Button
        size="sm"
        variant="ghost"
        icon={ArrowLeft}
        aria-label="Back to policies"
        onclick={() => form?.cancel()}
      >
        <span class="hidden sm:inline">Back to policies</span>
        <span class="sm:hidden">Back</span>
      </Button>{/if}
  {/snippet}
  {#key editor}
    {#if editor}
      <RuleEditor
        bind:this={form}
        {directory}
        initial={editor.draft}
        onsave={save}
        oncancel={() => (editor = undefined)}
      />
    {:else}
      <div class="page-gutter min-h-0 flex-1 space-y-5 overflow-y-auto py-4 sm:py-5">
        {#if error}<Notice>{error}</Notice>{/if}
        {#if setupError && !policies.length}
          <UnavailableState
            title="Synchronization unavailable"
            message={setupError}
            retry={refresh}
          />
        {:else}
          {#if setupError}<Notice>{setupError}</Notice>{/if}
          <PolicyOverview
            {policies}
            {directory}
            {loading}
            {starting}
            oncreate={() => (editor = {})}
            onduplicate={duplicate}
            onstart={start}
            onopen={(id) => void open(id)}
            onedit={edit}
            onremove={confirmRemove}
          />

          <Tabs.Root
            value={section}
            onValueChange={changeSection}
          >
            <div class="border-b border-border-subtle">
              <Tabs.List aria-label="Synchronization history tabs">
                <Tabs.Trigger value="runs">Run history</Tabs.Trigger>
                <Tabs.Trigger value="findings">Findings</Tabs.Trigger>
              </Tabs.List>
            </div>
            <Tabs.Content value="runs">
              <RunHistory
                {policies}
                {loading}
                {revision}
                onopen={(id) => void open(id)}
              />
            </Tabs.Content>
            <Tabs.Content value="findings">
              <FindingsPanel
                {directory}
                {policies}
                {revision}
                onopen={(id) => void open(id)}
                onedit={edit}
              />
            </Tabs.Content>
          </Tabs.Root>
        {/if}
      </div>
    {/if}
  {/key}
</PageFrame>

<AlertDialog.Root
  open={!!removal}
  onOpenChange={(open) => {
    if (!open && !deleting) removal = undefined;
  }}
>
  <AlertDialog.Confirm
    title="Delete policy?"
    confirmLabel="Delete policy"
    busy={deleting}
    error={deleteError}
    onconfirm={remove}
    onCloseAutoFocus={(event) => {
      event.preventDefault();
      (deleteTrigger?.isConnected ? deleteTrigger : document.getElementById("create-policy"))?.focus();
    }}
  >
    <strong>{removal?.draft.name}</strong> will no longer run. This can't be undone.
  </AlertDialog.Confirm>
</AlertDialog.Root>

<RunDialog
  {detail}
  loading={loadingRun}
  {directory}
  {policies}
  onclose={closeRun}
  onedit={edit}
  onupdate={(value) => {
    if (detail?.run.id !== value.run.id) return;
    if (detail.run.status !== value.run.status) revision++;
    detail = value;
  }}
/>
