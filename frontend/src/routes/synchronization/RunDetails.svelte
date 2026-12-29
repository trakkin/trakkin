<script lang="ts">
import ArrowRight from "@lucide/svelte/icons/arrow-right";
import CheckCheck from "@lucide/svelte/icons/check-check";
import GitCompare from "@lucide/svelte/icons/git-compare";
import { Button, Dialog, Disclosure, EmptyState, LoadingState, Notice, Tabs } from "@trakkin/svelte";
import { countLabel, sentenceLabel } from "@trakkin/svelte/format";
import { refreshWhileVisible } from "@trakkin/svelte/polling";
import { onDestroy } from "svelte";
import { getErrorMessage } from "#/lib/api/client.ts";
import * as Api from "#/lib/api/generated/client.ts";
import { latestRequest } from "#/lib/api/latest-request.ts";
import type { SourceDirectory } from "#/lib/api/source-directory.ts";
import RecoveryAction from "#/lib/components/RecoveryAction.svelte";
import { strategies } from "#/lib/presentation/policy.ts";
import { sessionRequest } from "#/lib/state/session.ts";
import FindingsPanel from "#/routes/synchronization/FindingsPanel.svelte";
import RunChange from "#/routes/synchronization/RunChange.svelte";
import RunChanges from "#/routes/synchronization/RunChanges.svelte";

type Props = {
  detail: Api.RunDetail;
  directory: SourceDirectory;
  policies: Api.Policy[];
  onedit: (policy: Api.Policy) => void;
  onupdate: (detail: Api.RunDetail) => void;
};

let { detail, directory, policies, onedit, onupdate }: Props = $props();
let busy = $state(false);
let revision = $state(0);
let error = $state("");
let refreshError = $state("");
const preparing = $derived(detail.run.status === "queued" || detail.run.status === "planning");
const active = $derived(preparing || detail.run.status === "applying");
const reviewable = $derived(
  detail.run.writeCount > 0 && (detail.run.status === "awaiting_review" || detail.run.status === "previewed"),
);
let section = $state<string>();
let viewport = $state<HTMLDivElement>();
const activeSection = $derived(section ?? (!detail.run.writeCount && detail.run.findingCount ? "findings" : "changes"));
const libraries = $derived(
  new Map([...directory.sources, ...directory.unavailable].map((entry) => [entry.source.id, entry])),
);
const route = $derived(
  detail.request?.sources.length === 1 && detail.request.destinations.length === 1
    ? [libraries.get(detail.request.sources[0]), libraries.get(detail.request.destinations[0])]
    : undefined,
);
const commands = latestRequest();
const impact = $derived(detail.impact);
const summary = $derived(
  impact
    ? [
        impact.entryRemovals && countLabel(impact.entryRemovals, "library entry removal"),
        impact.listRemovals && countLabel(impact.listRemovals, "list removal"),
        impact.noteChanges && countLabel(impact.noteChanges, "note change"),
        impact.entries && countLabel(impact.entries, "new entry", "new entries"),
        impact.clearances && countLabel(impact.clearances, "change that clears a field", "changes that clear a field"),
        impact.ratingChanges && countLabel(impact.ratingChanges, "rating change"),
        impact.statusChanges && countLabel(impact.statusChanges, "possible status change"),
        impact.completionChanges && countLabel(impact.completionChanges, "possible completion change"),
        impact.history && countLabel(impact.history, "history entry", "history entries"),
        impact.indirectHistory &&
          countLabel(impact.indirectHistory, "other change that may add a play", "other changes that may add a play"),
      ]
        .filter(Boolean)
        .join(" \u00b7 ")
    : "",
);

onDestroy(commands.cancel);

function changeSection(value: string) {
  section = value;
  if (viewport) viewport.scrollTop = 0;
}

$effect(() => {
  if (!active || busy) return;
  const { id } = detail.run;
  const request = new AbortController();
  const signal = AbortSignal.any([request.signal, sessionRequest().signal]);
  refreshWhileVisible(
    signal,
    () => 700,
    async (signal) => {
      const current = await Api.run(id, { signal });
      if (signal.aborted) return;
      refreshError = "";
      if (current.run.status !== detail.run.status) revision++;
      onupdate(current);
    },
    () => {
      refreshError = "Could not refresh this run. Trakkin will try again.";
    },
  );
  return () => request.abort();
});

async function perform(action: (signal: AbortSignal) => Promise<Api.RunDetail>) {
  if (busy) return;
  const signal = commands.start(sessionRequest().signal);
  busy = true;
  error = "";
  refreshError = "";
  try {
    const updated = await action(signal);
    if (!signal.aborted) {
      revision++;
      onupdate(updated);
    }
  } catch (cause) {
    if (!signal.aborted) error = getErrorMessage(cause, "Could not update the run.");
  } finally {
    if (!signal.aborted) busy = false;
  }
}

function review(decision: Api.ReviewDecision, write?: string) {
  const { id, reviewToken } = detail.run;
  return perform((signal) =>
    Api.review(id, { decision, reviewToken, writes: write ? [write] : undefined }, { signal }),
  );
}
</script>

{#snippet change(write: Api.WriteDetail, paging: boolean, nested: boolean)}
  <RunChange
    {write}
    {libraries}
    busy={busy || paging}
    {nested}
    showRoute={!route && !nested}
    onresolve={(action) =>
      void perform((signal) =>
        Api.resolveAttempt(detail.run.id, { action, write: write.id, attempt: write.attempts }, { signal }),
      )}
    onreview={(decision) => void review(decision, write.id)}
  />
{/snippet}

<section
  class="flex min-h-0 flex-1 flex-col"
  aria-label="Run details"
>
  <Tabs.Root
    value={activeSection}
    class="flex min-h-0 flex-1 flex-col"
    onValueChange={changeSection}
  >
    <div
      class="flex shrink-0 flex-col border-b border-border-subtle px-(--dialog-padding) sm:flex-row-reverse sm:items-center sm:justify-between sm:gap-4"
    >
      {#if route}
        <div class="flex min-w-0 items-center gap-2 pt-2.5 text-meta text-text-secondary sm:pt-0">
          {#each route as library, index}
            {#if index}<ArrowRight
                size={14}
                class="shrink-0 text-text-muted"
                aria-hidden="true"
              /><span class="sr-only">to</span>{/if}
            <span
              class="truncate"
              title={library?.connection.displayName}
            >
              {#if library && route[0]?.source.displayName === route[1]?.source.displayName}
                {library.connection.displayName} &middot;
              {/if}
              {library?.source.displayName ?? "Unavailable library"}
            </span>
          {/each}
        </div>
      {/if}
      <Tabs.List
        aria-label="Run sections"
        class="mr-auto shrink-0"
      >
        <Tabs.Trigger value="changes">
          Changes{detail.run.writeCount ? ` (${detail.run.writeCount.toLocaleString()})` : ""}
        </Tabs.Trigger>
        <Tabs.Trigger value="findings">
          Findings{detail.run.findingCount ? ` (${detail.run.findingCount.toLocaleString()})` : ""}
        </Tabs.Trigger>
        {#if detail.mappingRevision && detail.request}
          <Tabs.Trigger value="rules">Rules</Tabs.Trigger>
        {/if}
      </Tabs.List>
    </div>
    <div
      class="min-h-0 flex-1 overflow-y-auto overscroll-contain"
      bind:this={viewport}
    >
      <Tabs.Content
        flush
        value="changes"
        class="pb-3"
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
              {const library = $derived(libraries.get(group.destination))}
              <RunChanges
                {detail}
                {revision}
                {group}
                {busy}
                children={change}
                destination={route
                  ? undefined
                  : library
                    ? `${library.connection.displayName} \u00b7 ${library.source.displayName}`
                    : "Unavailable library"}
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
        class="p-(--dialog-padding)"
      >
        {#if reviewable && detail.run.findingCount}
          <p class="mb-3 text-label text-text-secondary">These findings stay open when you approve changes.</p>
        {/if}
        <FindingsPanel
          runId={detail.run.id}
          revision={detail.run.findingCount}
          {directory}
          {policies}
          {onedit}
        />
      </Tabs.Content>
      {#if detail.mappingRevision && detail.request}
        <Tabs.Content
          flush
          value="rules"
          class="space-y-3 p-(--dialog-padding) text-meta wrap-anywhere text-text-muted"
        >
          {#if detail.coverage}
            <p>
              {detail.coverage.incremental ? "Changed groups" : "Full libraries"}: {countLabel(
                detail.coverage.items,
                "item",
              )} evaluated
            </p>
          {/if}
          <div class="space-y-2 text-label text-text-secondary">
            {#each detail.request.memberships ?? [] as route (JSON.stringify( [route.destination, route.destinationList] ))}
              <p>
                {route.sourceList} &rarr; {route.destinationList} &middot; {route.mirror ? "Mirror" : "Additions"}
              </p>
            {/each}
            {#each detail.request.selections ?? [] as selected (selected.data)}
              <p>
                {sentenceLabel(selected.data)}: {strategies[selected.resolver].label}{selected.data === "progress"
                  ? " \u00b7 " + sentenceLabel(detail.request.progressCounting ?? "contiguous")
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
    <Notice
      banner
      tone="warning"
    >
      {error || refreshError}
      {#snippet actions()}<Button
          size="sm"
          disabled={busy}
          onclick={() => void perform((signal) => Api.run(detail.run.id, { signal }))}
        >
          Reload run
        </Button>{/snippet}
    </Notice>
  {/if}
  {#if active || reviewable}
    <Dialog.Footer>
      {#snippet feedback()}
        {#if reviewable && impact?.pending}
          <div class="max-h-[22dvh] space-y-1.5 overflow-y-auto">
            {#if summary}<p class="mb-2 text-meta text-text-secondary">{summary}</p>{/if}
            {#if impact.entryRemovals || impact.history}
              <Notice
                class="mb-2"
                tone="warning"
              >
                {#if impact.entryRemovals}
                  <p>Review each library entry removal before approving the remaining changes.</p>
                {/if}
                {#if impact.history}
                  <p>Approval includes history updates. If the sync stops early, a play may keep today's date.</p>
                {/if}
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
            await Api.cancel(detail.run.id, { signal });
            return Api.run(detail.run.id, { signal });
          })}
      >
        Cancel run
      </Button>
      {#if reviewable}
        <Button
          variant="primary"
          class="max-sm:flex-1"
          icon={CheckCheck}
          disabled={busy || impact?.pending === 0 || !!impact?.entryRemovals}
          onclick={() => void review({ action: "approve" })}
        >
          Approve all changes
        </Button>
      {/if}
    </Dialog.Footer>
  {/if}
</section>
