<script lang="ts">
import { getErrorMessage } from "$/lib/api/client";
import * as Api from "$/lib/api/generated/client";
import { latestRequest } from "$/lib/api/latest-request";
import { loadSourceDirectory, type SourceDirectory } from "$/lib/api/source-directory";
import PolicyForm from "$/routes/synchronization/PolicyForm.svelte";
import PolicyOverview from "$/routes/synchronization/PolicyOverview.svelte";
import RunDrawer from "$/routes/synchronization/RunDrawer.svelte";
import RunHistory from "$/routes/synchronization/RunHistory.svelte";
import { goto } from "$app/navigation";
import { page } from "$app/state";
import { AlertDialog, Notice, PageFrame, UnavailableState } from "@trakkin/svelte";
import { onDestroy, untrack } from "svelte";

let directory = $state<SourceDirectory>({ sources: [], unavailable: [] });
let policies = $state<Api.PolicyResponse[]>([]);
let selected = $state<Api.PolicyResponse>();
let editing = $state(false);
let detail = $state<Api.RunDetail>();
let loading = $state(true);
let setupError = $state("");
let loadingRun = $state(false);
let error = $state("");
let revision = $state(0);
let starting = $state<string>();
let removal = $state<Api.PolicyResponse>();
let deleting = $state(false);
let deleteError = $state("");
let deleteTrigger: HTMLElement | undefined;
const runParam = $derived(page.url.searchParams.get("run"));
const options = $derived(
  directory.sources.map(({ connection, source }) => ({
    label: `${connection.displayName} \u00b7 ${source.displayName}`,
    source: source.id,
  })),
);
const detailsRequest = latestRequest();
const lifecycle = new AbortController();

function refresh() {
  error = "";
  revision++;
}

$effect(() => {
  void revision;
  const request = new AbortController();
  const signal = request.signal;
  loading = true;
  setupError = "";
  void Promise.all([loadSourceDirectory(signal), Api.listPolicies({ signal })])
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
  return () => request.abort();
});

$effect(() => {
  const run = runParam;
  if (run) untrack(() => void open(run));
});
onDestroy(detailsRequest.cancel);
onDestroy(() => lifecycle.abort());

function edit(policy?: Api.PolicyResponse) {
  selected = policy;
  editing = true;
}

function saved() {
  editing = false;
  refresh();
}

function confirmRemove(policy: Api.PolicyResponse, trigger: HTMLElement) {
  deleteTrigger = trigger;
  deleteError = "";
  removal = policy;
}

async function remove() {
  if (!removal || deleting) return;
  const { id } = removal;
  const { signal } = lifecycle;
  deleting = true;
  deleteError = "";
  try {
    await Api.deletePolicy(id, { signal });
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

async function start(policy: Api.PolicyResponse) {
  const { signal } = lifecycle;
  starting = policy.id;
  error = "";
  try {
    const result = await Api.start(policy.id, { signal });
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
  const signal = detailsRequest.start();
  error = "";
  loadingRun = true;
  detail = undefined;
  try {
    const result = await Api.run(id, { signal });
    if (!signal.aborted) detail = result;
  } catch (cause) {
    if (!signal.aborted) error = getErrorMessage(cause, "Could not open the run.");
  } finally {
    if (!signal.aborted) loadingRun = false;
  }
}

function closeRun() {
  detailsRequest.cancel();
  loadingRun = false;
  detail = undefined;
  if (page.url.searchParams.has("run")) {
    const url = new URL(page.url);
    url.searchParams.delete("run");
    void goto(url, { replaceState: true, keepFocus: true, noScroll: true });
  }
}
</script>

<PageFrame
  title="Synchronization"
  refresh={{ label: "Refresh synchronization", busy: loading, onclick: refresh }}
>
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
        oncreate={() => edit()}
        onstart={start}
        onedit={edit}
        onremove={confirmRemove}
      />
      <RunHistory
        {policies}
        {revision}
        onopen={(id) => void open(id)}
      />
    {/if}
  </div>
</PageFrame>

<PolicyForm
  bind:open={editing}
  {options}
  policy={selected}
  onsaved={saved}
/>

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
    <strong>{removal?.displayName}</strong> will no longer run. This can't be undone.
  </AlertDialog.Confirm>
</AlertDialog.Root>

<RunDrawer
  {detail}
  loading={loadingRun}
  {directory}
  onclose={closeRun}
  onupdate={(value) => {
    if (detail?.run.id !== value.run.id) return;
    if (detail.run.status !== value.run.status) revision++;
    detail = value;
  }}
/>
