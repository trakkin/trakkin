<script lang="ts">
import ArrowRight from "@lucide/svelte/icons/arrow-right";
import CheckCheck from "@lucide/svelte/icons/check-check";
import GitCompare from "@lucide/svelte/icons/git-compare";
import {
  Button,
  Chip,
  Dialog,
  Disclosure,
  EmptyState,
  LoadingState,
  MediaArtwork,
  Notice,
  Tabs,
} from "@trakkin/svelte";
import { countLabel, joined, sentenceLabel } from "@trakkin/svelte/format";
import { refreshWhileVisible } from "@trakkin/svelte/polling";
import { getAbortSignal, onDestroy } from "svelte";
import { getErrorMessage } from "#/lib/api/client.ts";
import {
  cancelRun,
  getRun,
  resolveWrite,
  reviewRun,
  type Policy,
  type ReviewDecision,
  type RunDetail,
  type WriteDetail,
} from "#/lib/api/generated/client.ts";
import { latestRequest } from "#/lib/api/latest-request.ts";
import type { LibraryDirectory } from "#/lib/api/library-directory.ts";
import RecoveryAction from "#/lib/components/RecoveryAction.svelte";
import { iconImages } from "#/lib/presentation/artwork.ts";
import { libraryName } from "#/lib/presentation/connections.ts";
import { strategies } from "#/lib/presentation/policy.ts";
import { isActive, isPreparing, isReviewable } from "#/lib/presentation/synchronization.ts";
import FindingsPanel from "#/routes/synchronization/FindingsPanel.svelte";
import RunChange from "#/routes/synchronization/RunChange.svelte";
import RunChanges from "#/routes/synchronization/RunChanges.svelte";

type Props = {
  detail: RunDetail;
  directory: LibraryDirectory;
  policies: Policy[];
  onedit: (policy: Policy) => void;
  onupdated: (detail: RunDetail) => void;
};

let { detail, directory, policies, onedit, onupdated }: Props = $props();

let busy = $state(false);
let revision = $state(0);
let error = $state("");
let refreshError = $state("");
let section = $state<string>();
let viewport = $state<HTMLDivElement>();
const commands = latestRequest();
const preparing = $derived(isPreparing(detail.run.status));
const active = $derived(isActive(detail.run.status));
const reviewable = $derived(detail.run.writeCount > 0 && isReviewable(detail.run.status));
const activeSection = $derived(section ?? (!detail.run.writeCount && detail.run.findingCount ? "findings" : "changes"));
const route = $derived(
  detail.route?.sources.length === 1 && detail.route.destinations.length === 1
    ? [detail.route.sources[0], detail.route.destinations[0]].map((id) => directory.byId.get(id))
    : undefined,
);
const impact = $derived(detail.impact);
const summary = $derived(
  impact &&
    joined(
      impact.entryRemovals && countLabel(impact.entryRemovals, "library entry removal"),
      impact.listRemovals && countLabel(impact.listRemovals, "list removal"),
      impact.noteChanges && countLabel(impact.noteChanges, "note change"),
      impact.entries && countLabel(impact.entries, "new entry", "new entries"),
      impact.clearances && countLabel(impact.clearances, "change that clears a field", "changes that clear a field"),
      impact.ratingChanges && countLabel(impact.ratingChanges, "rating change"),
      impact.statusChanges && countLabel(impact.statusChanges, "possible status change"),
      impact.completionChanges && countLabel(impact.completionChanges, "possible completion change"),
      impact.history && countLabel(impact.history, "history entry", "history entries"),
      impact.undated && `${impact.undated.toLocaleString()} without a date`,
    ),
);

$effect(() => {
  if (!active || busy) return;
  const { id } = detail.run;
  refreshWhileVisible(
    getAbortSignal(),
    () => 700,
    async (signal) => {
      const current = await getRun(id, { signal });
      if (signal.aborted) return;
      refreshError = "";
      if (current.run.status !== detail.run.status) revision++;
      onupdated(current);
    },
    () => (refreshError = "Couldn't refresh this run. Trakkin will try again."),
  );
});

onDestroy(commands.cancel);

function changeSection(value: string) {
  section = value;
  if (viewport) viewport.scrollTop = 0;
}

async function perform(action: (signal: AbortSignal) => Promise<RunDetail>) {
  if (busy) return;
  const signal = commands.start();
  busy = true;
  error = "";
  refreshError = "";
  try {
    const updated = await action(signal);
    if (!signal.aborted) {
      revision++;
      onupdated(updated);
    }
  } catch (cause) {
    if (!signal.aborted) error = getErrorMessage(cause, "Couldn't update the run.");
  } finally {
    if (!signal.aborted) busy = false;
  }
}

function review(decision: ReviewDecision, write?: string) {
  const { id, reviewToken } = detail.run;
  return perform((signal) => reviewRun(id, { decision, reviewToken, writes: write ? [write] : undefined }, { signal }));
}
</script>

{#snippet change(write: WriteDetail, paging: boolean, nested: boolean)}
  <RunChange
    {write}
    libraries={directory.byId}
    busy={busy || paging}
    {nested}
    single={detail.run.writeCount === 1}
    showRoute={!route && !nested}
    onresolve={(action) =>
      void perform((signal) =>
        resolveWrite(detail.run.id, { action, write: write.id, attempt: write.attempts }, { signal }),
      )}
    onreview={(decision) => void review(decision, write.id)}
  />
{/snippet}

<section
  class="flex min-h-0 flex-auto flex-col"
  aria-label="Run details"
>
  <Tabs.Root
    value={activeSection}
    class="flex min-h-0 flex-auto flex-col"
    onValueChange={changeSection}
  >
    <div class="shrink-0 border-b border-border-subtle px-(--dialog-padding)">
      {#if route}
        <div
          class="flex items-center gap-3 pt-3 pb-1 sm:gap-5"
          aria-label="Sync direction"
        >
          {#each route as entry, index}
            {#if index}
              <ArrowRight
                size={16}
                class="shrink-0 text-text-muted"
                aria-hidden="true"
              />
              <span class="sr-only">to</span>
            {/if}
            {#if entry}
              {const images = $derived(
                iconImages(entry.library.icon, entry.connection.icon, entry.connection.providerIcon),
              )}
              <div
                class="flex min-w-0 items-center gap-2.5"
                title={libraryName(entry)}
              >
                {#if images.length}<MediaArtwork
                    shape="square"
                    frame="thumbnail"
                    class="size-7 shrink-0 sm:size-8"
                    {images}
                  />{/if}
                <div class="min-w-0">
                  <p class="truncate text-label font-semibold">{entry.connection.displayName}</p>
                  <p class="truncate text-meta text-text-muted">
                    {joined(entry.library.displayName, entry.library.accountDisplayName)}
                  </p>
                </div>
              </div>
            {:else}
              <p class="min-w-0 text-meta text-text-muted">Unavailable library</p>
            {/if}
          {/each}
        </div>
      {/if}
      <Tabs.List
        aria-label="Run sections"
        class="mr-auto shrink-0"
      >
        <Tabs.Trigger value="changes">
          Changes{#if detail.run.writeCount}<Chip
              size="xs"
              class="ml-1.5"
            >
              {detail.run.writeCount.toLocaleString()}
            </Chip>{/if}
        </Tabs.Trigger>
        <Tabs.Trigger value="findings">
          Findings{#if detail.run.findingCount}<Chip
              size="xs"
              class="ml-1.5"
            >
              {detail.run.findingCount.toLocaleString()}
            </Chip>{/if}
        </Tabs.Trigger>
        {#if detail.mappingRevision && detail.route}
          <Tabs.Trigger value="rules">Rules</Tabs.Trigger>
        {/if}
      </Tabs.List>
    </div>
    <div
      class="min-h-0 flex-auto overflow-y-auto overscroll-contain"
      bind:this={viewport}
    >
      <Tabs.Content
        flush
        value="changes"
        class="pb-1"
      >
        {#if detail.run.writeCount && ["completed", "cancelled", "failed"].includes(detail.run.status)}
          <Disclosure
            icon={GitCompare}
            class="px-(--dialog-padding) py-3"
            label="Undo changes"
          >
            <RecoveryAction target={{ kind: "run", id: detail.run.id }} />
          </Disclosure>
        {/if}
        {#if detail.run.trigger === "recovery" && !preparing}
          <p class="border-b border-border-subtle px-(--dialog-padding) py-2 text-meta text-text-secondary">
            Compared {countLabel(detail.coverage?.items ?? 0, "item")}. Only verified, supported changes are listed.
            History and external activity may remain.
          </p>
        {/if}
        {#if detail.writes.length || detail.groups?.length}
          {#key detail.run.reviewToken}
            {#each detail.groups ?? [] as group (JSON.stringify([group.destination, group.parent]))}
              <RunChanges
                {detail}
                {revision}
                {group}
                {busy}
                children={change}
                destination={route ? undefined : libraryName(directory.byId.get(group.destination))}
              />
            {/each}
            {#if detail.writes.length}
              <RunChanges
                {detail}
                {revision}
                {busy}
                children={change}
              />
            {/if}
          {/key}
        {:else if preparing}
          <LoadingState
            inline
            label="Planning changes&hellip;"
          />
        {:else}
          <EmptyState
            compact
            icon={GitCompare}
            title="No changes in this run"
          />
        {/if}
      </Tabs.Content>
      <Tabs.Content
        flush
        value="findings"
        class="space-y-3 p-(--dialog-padding)"
      >
        <FindingsPanel
          runId={detail.run.id}
          revision={detail.run.findingCount}
          {directory}
          {policies}
          {onedit}
        />
      </Tabs.Content>
      {#if detail.mappingRevision && detail.route}
        <Tabs.Content
          flush
          value="rules"
          class="space-y-3 p-(--dialog-padding) text-meta wrap-anywhere text-text-muted"
        >
          {#if detail.coverage}
            <p>
              {detail.coverage.incremental ? "Changed groups" : "Full libraries"}:
              {countLabel(detail.coverage.items, "item")} evaluated
            </p>
          {/if}
          <div class="space-y-2 text-label text-text-secondary">
            {#each detail.route.memberships ?? [] as route (JSON.stringify([route.destination, route.destinationList]))}
              <p>{route.sourceList} &rarr; {route.destinationList} &middot; {route.mirror ? "Mirror" : "Additions"}</p>
            {/each}
            {#each detail.route.channels ?? [] as selected (selected.channel)}
              <p>
                {sentenceLabel(selected.channel)}: {strategies[selected.resolver].label}{selected.channel === "progress"
                  ? " \u00b7 " + sentenceLabel(detail.route.progressCounting ?? "contiguous")
                  : ""}
              </p>
            {/each}
          </div>
          <p>Mapping revision: {detail.mappingRevision}</p>
        </Tabs.Content>
      {/if}
    </div>
  </Tabs.Root>
  {#if error || refreshError}
    <Notice banner>
      {error || refreshError}
      {#snippet actions()}
        <Button
          size="sm"
          disabled={busy}
          onclick={() => perform((signal) => getRun(detail.run.id, { signal }))}
        >
          Retry
        </Button>
      {/snippet}
    </Notice>
  {/if}
  {#if active || reviewable}
    <Dialog.Footer>
      {#snippet feedback()}
        {#if reviewable && impact?.pending && (summary || detail.run.findingCount)}
          <div class="max-h-[22dvh] space-y-1.5 overflow-y-auto">
            {#if summary}<p class="text-meta text-text-secondary">{summary}</p>{/if}
            {#if detail.run.findingCount}
              <p class="text-meta text-text-muted">
                Approving changes leaves {countLabel(detail.run.findingCount, "finding")} open.
              </p>
            {/if}
            {#if impact.entryRemovals}
              <Notice
                class="mb-2"
                tone="warning"
              >
                Review each library entry removal before approving the remaining changes.
              </Notice>
            {/if}
          </div>
        {/if}
      {/snippet}
      {#if reviewable && impact?.pending}
        <span class="mr-auto text-label font-medium tabular-nums max-sm:basis-full">
          {countLabel(impact.pending, "pending change")}
        </span>
      {/if}
      <Button
        variant="ghost"
        disabled={busy}
        onclick={() =>
          void perform(async (signal) => {
            await cancelRun(detail.run.id, { signal });
            return getRun(detail.run.id, { signal });
          })}
      >
        Cancel run
      </Button>
      {#if reviewable && activeSection !== "changes"}
        <Button
          variant="primary"
          onclick={() => changeSection("changes")}
        >
          Review changes
        </Button>
      {:else if reviewable}
        <Button
          variant="primary"
          class="max-sm:flex-1"
          icon={CheckCheck}
          disabled={busy || impact?.pending === 0 || !!impact?.entryRemovals}
          onclick={() => review({ action: "approve" })}
        >
          {detail.run.writeCount === 1 && !impact?.entryRemovals ? "Approve change" : "Approve all changes"}
        </Button>
      {/if}
    </Dialog.Footer>
  {/if}
</section>
