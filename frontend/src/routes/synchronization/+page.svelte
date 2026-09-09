<script lang="ts">
import { getErrorMessage } from "$/lib/api/client";
import {
  deletePolicy,
  listConnections,
  listPolicies,
  listRuns,
  listSources,
  startRun,
  type PolicyResponse,
  type RunResponse,
} from "$/lib/api/generated/client";
import { runStatus } from "$/lib/runs";
import type { Option } from "$/routes/synchronization/LibrarySelect.svelte";
import PolicyForm from "$/routes/synchronization/PolicyForm.svelte";
import { goto } from "$app/navigation";
import { resolve } from "$app/paths";
import { Pencil, Play, Plus, RefreshCw, Trash2 } from "@lucide/svelte";
import {
  AlertDialog,
  Button,
  EmptyState,
  IconButton,
  LoadingState,
  Notice,
  PageFrame,
  Panel,
  SectionHeading,
} from "@trakkin/svelte";
import { onMount } from "svelte";

let options = $state.raw<Option[]>([]);
let policies = $state.raw<PolicyResponse[]>();
let runs = $state.raw<RunResponse[]>([]);
let selected = $state.raw<PolicyResponse>();
let editing = $state(false);
let confirming = $state(false);
let starting = $state("");
let busy = $state(false);
let error = $state("");
let deletionError = $state("");

onMount(refresh);

async function refresh() {
  try {
    [options, policies, runs] = await Promise.all([loadOptions(), listPolicies(), listRuns()]);
    error = "";
  } catch (cause) {
    error = getErrorMessage(cause, "The policies could not be loaded");
  }
}

async function loadOptions() {
  const connections = await listConnections();
  const sources = await Promise.all(connections.map(({ id }) => listSources(id).catch(() => [])));
  return connections.flatMap(({ displayName }, index) =>
    sources[index].map((source) => ({
      label: `${displayName} \u00b7 ${source.displayName}`,
      source: source.id,
    })),
  );
}

function edit(policy?: PolicyResponse) {
  selected = policy;
  editing = true;
}

async function saved() {
  editing = false;
  await refresh();
}

function askToDelete(policy: PolicyResponse) {
  selected = policy;
  deletionError = "";
  confirming = true;
}

async function remove() {
  if (!selected) return;
  busy = true;
  try {
    await deletePolicy(selected.id);
    confirming = false;
    await refresh();
  } catch (cause) {
    deletionError = getErrorMessage(cause, "The policy could not be deleted");
  } finally {
    busy = false;
  }
}

async function start(policy: PolicyResponse) {
  starting = policy.id;
  try {
    const run = await startRun(policy.id);
    await goto(resolve("/synchronization/[run]", { run: run.id }));
  } catch (cause) {
    error = getErrorMessage(cause, "The policy could not be run");
  } finally {
    starting = "";
  }
}

function schedule({ intervalMinutes, nextRunAt, requiresReview }: PolicyResponse) {
  const next = nextRunAt && new Date(nextRunAt).toLocaleString();
  const when = next ? `Every ${intervalMinutes} minutes, next at ${next}` : "Runs by hand";
  return requiresReview ? `${when}. Changes wait for a review` : when;
}

function summary({ changes, applied, failed }: RunResponse) {
  if (!changes) return "No changes";
  return [`${applied} of ${changes} written`, failed && `${failed} failed`].filter(Boolean).join(", ");
}
</script>

<PageFrame title="Synchronization">
  {#snippet actions()}
    <Button
      variant="primary"
      icon={Plus}
      onclick={() => edit()}>Create policy</Button
    >
  {/snippet}
  {#if error}<Notice banner>{error}</Notice>{/if}
  {#if policies?.length}
    <div class="page-gutter grid min-h-0 flex-1 content-start gap-6 overflow-y-auto py-4">
      <Panel>
        <ul class="divide-y divide-border-subtle">
          {#each policies as policy (policy.id)}
            <li class="flex items-start gap-3 px-4 py-3">
              <div class="min-w-0 flex-1">
                <p>{policy.displayName}</p>
                <p class="text-label wrap-anywhere text-text-secondary">
                  {policy.source.name} &rarr; {policy.destination.name}
                </p>
                <p class="text-meta text-text-muted">{schedule(policy)}</p>
              </div>
              <IconButton
                label={`Run ${policy.displayName}`}
                size="sm"
                icon={Play}
                loading={starting === policy.id}
                onclick={() => start(policy)}
              />
              <IconButton
                label={`Edit ${policy.displayName}`}
                size="sm"
                icon={Pencil}
                onclick={() => edit(policy)}
              />
              <IconButton
                label={`Delete ${policy.displayName}`}
                size="sm"
                variant="danger"
                icon={Trash2}
                onclick={() => askToDelete(policy)}
              />
            </li>
          {/each}
        </ul>
      </Panel>

      {#if runs.length}
        <section>
          <SectionHeading class="mb-2">Runs</SectionHeading>
          <Panel>
            <ul class="divide-y divide-border-subtle">
              {#each runs as run (run.id)}
                <li class="flex flex-wrap items-baseline justify-between gap-3 px-4 py-3">
                  <a
                    href={resolve("/synchronization/[run]", { run: run.id })}
                    class="hover:text-accent">{run.policyName}</a
                  >
                  <span class="text-text-muted">
                    {runStatus[run.status]}{run.status === "completed" ? `. ${summary(run)}` : ""}
                    <time
                      datetime={run.createdAt}
                      class="ml-3">{new Date(run.createdAt).toLocaleString()}</time
                    >
                  </span>
                </li>
              {/each}
            </ul>
          </Panel>
        </section>
      {/if}
    </div>
  {:else if policies}
    <EmptyState
      fill
      icon={RefreshCw}
      title="No policies"
      description="A policy copies what you have watched from one library to another."
    />
  {:else if !error}
    <LoadingState />
  {/if}
</PageFrame>

<PolicyForm
  bind:open={editing}
  {options}
  policy={selected}
  onsaved={saved}
/>

<AlertDialog.Root bind:open={confirming}>
  <AlertDialog.Confirm
    title={`Delete ${selected?.displayName}?`}
    confirmLabel="Delete"
    error={deletionError}
    {busy}
    onconfirm={remove}
  >
    <p>Its runs are deleted too. Changes that were already written stay.</p>
  </AlertDialog.Confirm>
</AlertDialog.Root>
