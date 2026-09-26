<script lang="ts">
import { getErrorMessage } from "$/lib/api/client";
import {
  checkMappingSource,
  listMappingSources,
  removeMappingSource,
  type MappingSourceResponse,
} from "$/lib/api/generated/client";
import MappingNavigation from "$/routes/mappings/MappingNavigation.svelte";
import MappingSourceForm from "$/routes/mappings/sources/MappingSourceForm.svelte";
import { GitBranch, Plus, RefreshCw, Trash2 } from "@lucide/svelte";
import {
  AlertDialog,
  Button,
  Chip,
  EmptyState,
  IconButton,
  LoadingState,
  Notice,
  PageFrame,
  Panel,
} from "@trakkin/svelte";
import { onMount } from "svelte";

const pollInterval = 2_000;

let sources = $state.raw<MappingSourceResponse[]>();
let adding = $state(false);
let removing = $state.raw<MappingSourceResponse>();
let confirming = $state(false);
let busy = $state(false);
let error = $state("");
let removalError = $state("");
let checking = $state.raw<Record<string, string | null | undefined>>({});

onMount(() => {
  void refresh();
  const timer = setInterval(refresh, pollInterval);
  return () => clearInterval(timer);
});

async function refresh() {
  try {
    sources = await listMappingSources();
    error = "";
  } catch (cause) {
    error = getErrorMessage(cause, "The mapping sources could not be loaded");
  }
}

function isChecking({ id, checkedAt }: MappingSourceResponse) {
  return !checkedAt || checking[id] === checkedAt;
}

async function check({ id, checkedAt }: MappingSourceResponse) {
  checking = { ...checking, [id]: checkedAt };
  try {
    await checkMappingSource(id);
  } catch (cause) {
    checking = { ...checking, [id]: undefined };
    error = getErrorMessage(cause, "The mapping source could not be checked");
  }
}

function askToRemove(source: MappingSourceResponse) {
  removing = source;
  removalError = "";
  confirming = true;
}

async function remove() {
  if (!removing) return;
  busy = true;
  try {
    await removeMappingSource(removing.id);
    confirming = false;
    await refresh();
  } catch (cause) {
    removalError = getErrorMessage(cause, "The mapping source could not be removed");
  } finally {
    busy = false;
  }
}

async function added() {
  adding = false;
  await refresh();
}
</script>

<PageFrame
  title="Mappings"
  documentTitle="Mapping sources"
>
  {#snippet actions()}
    <Button
      variant="primary"
      icon={Plus}
      onclick={() => (adding = true)}>Add source</Button
    >
  {/snippet}
  <MappingNavigation />
  {#if error}<Notice banner>{error}</Notice>{/if}
  {#if sources?.length}
    <div class="page-gutter min-h-0 flex-1 overflow-y-auto py-4">
      <Panel>
        <ul class="divide-y divide-border-subtle">
          {#each sources as source (source.id)}
            <li class="flex items-start gap-3 px-4 py-3">
              <div class="min-w-0 flex-1">
                <p class="flex flex-wrap items-center gap-2">
                  {source.displayName}
                  {#if source.error}<Chip tone="danger">Check failed</Chip>{/if}
                </p>
                <p class="text-meta wrap-anywhere text-text-muted">{source.repository} &middot; {source.branch}</p>
                {#if source.error}
                  <p class="mt-1 text-label wrap-anywhere text-danger">{source.error}</p>
                {/if}
                {#if source.revision && source.checkedAt}
                  <p class="mt-1 text-label text-text-secondary">
                    {source.mappingCount.toLocaleString()} mappings at
                    <span class="font-mono">{source.revision.slice(0, 7)}</span>, checked
                    <time datetime={source.checkedAt}>{new Date(source.checkedAt).toLocaleString()}</time>
                  </p>
                {/if}
              </div>
              <IconButton
                label={`Look for new mappings in ${source.displayName}`}
                size="sm"
                icon={RefreshCw}
                loading={isChecking(source)}
                onclick={() => check(source)}
              />
              <IconButton
                label={`Remove ${source.displayName}`}
                size="sm"
                variant="danger"
                icon={Trash2}
                onclick={() => askToRemove(source)}
              />
            </li>
          {/each}
        </ul>
      </Panel>
    </div>
  {:else if sources}
    <EmptyState
      fill
      icon={GitBranch}
      title="No mapping sources"
      description="Mappings say which entries of two services are the same. Add a Git repository that publishes them."
    />
  {:else if !error}
    <LoadingState />
  {/if}
</PageFrame>

<MappingSourceForm
  bind:open={adding}
  onadded={added}
/>

<AlertDialog.Root bind:open={confirming}>
  <AlertDialog.Confirm
    title={`Remove ${removing?.displayName}?`}
    confirmLabel="Remove"
    error={removalError}
    {busy}
    onconfirm={remove}
  >
    <p>Later runs no longer use its mappings. Changes that were already written stay.</p>
  </AlertDialog.Confirm>
</AlertDialog.Root>
