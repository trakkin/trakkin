<script lang="ts">
import { goto } from "$app/navigation";
import { page } from "$app/state";
import ArrowLeft from "@lucide/svelte/icons/arrow-left";
import { AlertDialog, Button, Notice, PageFrame, Tabs, UnavailableState } from "@trakkin/svelte";
import { refreshWhileVisible } from "@trakkin/svelte/polling";
import { getAbortSignal, onDestroy, untrack } from "svelte";
import { ApiRequestError, getErrorMessage } from "#/lib/api/client.ts";
import {
  createPolicy,
  deletePolicy,
  getRun,
  listPolicies,
  startRun,
  updatePolicy,
  type Policy,
  type PolicyDraft,
  type RunDetail,
} from "#/lib/api/generated/client.ts";
import { latestRequest } from "#/lib/api/latest-request.ts";
import { emptyLibraryDirectory, loadLibraryDirectory, type LibraryDirectory } from "#/lib/api/library-directory.ts";
import { onCreateAction } from "#/lib/state/create-action.svelte.ts";
import { focusReturn } from "#/lib/state/focus.ts";
import FindingsPanel from "#/routes/synchronization/FindingsPanel.svelte";
import PolicyEditor from "#/routes/synchronization/PolicyEditor.svelte";
import PolicyOverview from "#/routes/synchronization/PolicyOverview.svelte";
import RunDialog from "#/routes/synchronization/RunDialog.svelte";
import RunHistory from "#/routes/synchronization/RunHistory.svelte";

type Editor = { policy?: Policy; draft?: PolicyDraft };

const detailsRequest = latestRequest();
const focus = focusReturn("new-policy");
let directory = $state.raw<LibraryDirectory>(emptyLibraryDirectory);
let policies = $state<Policy[]>([]);
let editor = $state<Editor>();
let form = $state<{ cancel: () => void }>();
let detail = $state<RunDetail>();
let loading = $state(true);
let setupError = $state("");
let loadingRun = $state(false);
let error = $state("");
let revision = $state(0);
let starting = $state<{ id: string; preview: boolean }>();
let removal = $state<Policy>();
let deleting = $state(false);
let deleteError = $state("");
const section = $derived(page.url.searchParams.get("tab") === "findings" ? "findings" : "runs");
const runParam = $derived(page.url.searchParams.get("run"));

onCreateAction(
  () => !loading && !setupError,
  () => (editor = {}),
);

$effect(() => {
  void revision;
  const signal = getAbortSignal();
  void load(signal);
  refreshWhileVisible(
    signal,
    () => 30_000,
    async (signal) => {
      if (loading || editor || removal || starting) return;
      const [libraries, available] = await Promise.all([loadLibraryDirectory(signal), listPolicies({ signal })]);
      if (!signal.aborted && !editor) {
        directory = libraries;
        policies = available;
        setupError = "";
      }
    },
  );
});

$effect(() => {
  const run = runParam;
  if (run) untrack(() => void open(run));
});

onDestroy(detailsRequest.cancel);

async function load(signal: AbortSignal) {
  loading = true;
  setupError = "";
  try {
    const [libraries, available] = await Promise.all([loadLibraryDirectory(signal), listPolicies({ signal })]);
    if (signal.aborted) return;
    directory = libraries;
    policies = available;
  } catch (cause) {
    if (!signal.aborted) setupError = getErrorMessage(cause, "Couldn't load synchronization.");
  } finally {
    if (!signal.aborted) loading = false;
  }
}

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

async function edit(policy: Policy) {
  if (detail || loadingRun) await closeRun();
  editor = { policy, draft: policy.draft };
}

function duplicate(policy: Policy) {
  const name = Array.from(`Copy of ${policy.draft.name}`).slice(0, 160).join("");
  editor = { draft: { ...policy.draft, name, enabled: false } };
}

async function save(draft: PolicyDraft) {
  const current = editor;
  if (current?.policy) await updatePolicy(current.policy.id, { policy: draft, revision: current.policy.revision });
  else await createPolicy(draft);
  if (editor === current) {
    editor = undefined;
    revision++;
  }
}

function confirmRemove(policy: Policy, trigger: HTMLElement) {
  focus.remember(trigger);
  deleteError = "";
  removal = policy;
}

async function remove() {
  if (!removal || deleting) return;
  const { id } = removal;
  deleting = true;
  deleteError = "";
  try {
    await deletePolicy(id);
    policies = policies.filter((policy) => policy.id !== id);
    removal = undefined;
    refresh();
  } catch (cause) {
    deleteError = getErrorMessage(cause, "Couldn't delete the policy.");
  } finally {
    deleting = false;
  }
}

async function start(policy: Policy, preview: boolean) {
  starting = { id: policy.id, preview };
  error = "";
  try {
    const result = await startRun(policy.id, { preview }).catch(async (cause: unknown) => {
      if (!(cause instanceof ApiRequestError) || cause.code !== "sync_changed") throw cause;
      const available = await listPolicies();
      const active = available.find(({ id }) => id === policy.id)?.activeRun;
      if (!active) throw cause;
      return getRun(active.id);
    });
    detailsRequest.cancel();
    loadingRun = false;
    detail = result;
    revision++;
  } catch (cause) {
    error = getErrorMessage(cause, "Couldn't start the run.");
  } finally {
    starting = undefined;
  }
}

async function open(id: string) {
  const signal = detailsRequest.start();
  error = "";
  loadingRun = true;
  detail = undefined;
  try {
    const result = await getRun(id, { signal });
    if (signal.aborted) return;
    detail = result;
    const active = policies.find((policy) => policy.id === result.run.policyId)?.activeRun;
    if (active?.id === id && active.status !== result.run.status) revision++;
  } catch (cause) {
    if (!signal.aborted) error = getErrorMessage(cause, "Couldn't open the run.");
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
  title={editor ? (editor.policy ? "Edit policy" : "New policy") : "Synchronization"}
  documentTitle="Synchronization"
  refresh={editor ? undefined : { label: "Refresh synchronization", loading, onclick: refresh }}
>
  {#snippet actions()}
    {#if editor}
      <Button
        size="sm"
        variant="ghost"
        icon={ArrowLeft}
        aria-label="Back to policies"
        onclick={() => form?.cancel()}
      >
        <span class="hidden sm:inline">Back to policies</span>
        <span class="sm:hidden">Back</span>
      </Button>
    {/if}
  {/snippet}
  {#key editor}
    {#if editor}
      <PolicyEditor
        bind:this={form}
        {directory}
        initial={editor.draft}
        editing={!!editor.policy}
        onsave={save}
        oncancel={() => (editor = undefined)}
      />
    {:else}
      <div class="page-gutter min-h-0 flex-1 space-y-(--section-gap) overflow-y-auto py-(--section-gap)">
        {#if error}<Notice>{error}</Notice>{/if}
        {#if setupError && !policies.length}
          <UnavailableState
            title="Synchronization unavailable"
            description={setupError}
            onretry={refresh}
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
    onCloseAutoFocus={focus.restore}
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
  onupdated={(value) => {
    if (detail?.run.id !== value.run.id) return;
    if (detail.run.status !== value.run.status) revision++;
    detail = value;
  }}
/>
