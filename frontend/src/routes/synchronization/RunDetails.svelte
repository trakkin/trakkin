<script lang="ts">
import CheckCheck from "@lucide/svelte/icons/check-check";
import GitCompare from "@lucide/svelte/icons/git-compare";
import ListFilter from "@lucide/svelte/icons/list-filter";
import { Button, Chip, Dialog, Disclosure, EmptyState, LoadingState, Notice, Tabs } from "@trakkin/svelte";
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

type Props = {
  detail: Api.RunDetail;
  directory: SourceDirectory;
  policies: Api.Policy[];
  onedit: (policy: Api.Policy) => void;
  onupdate: (detail: Api.RunDetail) => void;
};

let { detail, directory, policies, onedit, onupdate }: Props = $props();
let busy = $state(false);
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
let extra = $state.raw<Api.WritesPage>();
let paging = $state(false);
const writes = $derived([...detail.writes, ...(extra?.writes ?? [])]);
const next = $derived(extra ? extra.nextCursor : detail.nextWriteCursor);
const pages = latestRequest();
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

onDestroy(pages.cancel);
onDestroy(commands.cancel);

function changeSection(value: string) {
  section = value;
  if (viewport) viewport.scrollTop = 0;
}

async function loadWrites(refresh = false) {
  const signal = pages.start(sessionRequest().signal);
  let cursor = refresh ? detail.nextWriteCursor : next;
  const loaded = refresh ? [] : [...(extra?.writes ?? [])];
  const target = refresh ? (extra?.writes.length ?? 0) : loaded.length + 1;
  paging = true;
  error = "";
  try {
    while (cursor && loaded.length < target) {
      const page = await Api.runWrites(detail.run.id, { cursor }, { signal });
      if (signal.aborted) return;
      loaded.push(...page.writes);
      cursor = page.nextCursor;
    }
    extra = loaded.length ? { writes: loaded, nextCursor: cursor } : undefined;
  } catch (cause) {
    if (!signal.aborted) {
      if (refresh) extra = undefined;
      error = getErrorMessage(cause, "Could not load more changes.");
    }
  } finally {
    if (!signal.aborted) paging = false;
  }
}

function update(value: Api.RunDetail, refresh: boolean) {
  if (value.run.reviewToken !== detail.run.reviewToken) {
    pages.cancel();
    extra = undefined;
    paging = false;
  }
  onupdate(value);
  if (refresh && (extra || paging)) void loadWrites(true);
}

$effect(() => {
  if (!active || busy) return;
  const { id, status } = detail.run;
  const request = new AbortController();
  const signal = AbortSignal.any([request.signal, sessionRequest().signal]);
  refreshWhileVisible(
    signal,
    () => 700,
    async (signal) => {
      const current = await Api.run(id, { signal });
      if (signal.aborted) return;
      refreshError = "";
      update(current, current.run.status !== status);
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
    if (!signal.aborted) update(updated, true);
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

<section
  class="flex min-h-0 flex-1 flex-col"
  aria-label="Run details"
>
  <Tabs.Root
    value={activeSection}
    class="flex min-h-0 flex-1 flex-col"
    onValueChange={changeSection}
  >
    <div class="shrink-0 border-b border-border-subtle px-(--dialog-padding)">
      <Tabs.List aria-label="Run sections">
        <Tabs.Trigger value="changes">
          Changes{detail.run.writeCount ? ` (${detail.run.writeCount.toLocaleString()})` : ""}
        </Tabs.Trigger>
        <Tabs.Trigger value="findings">
          Findings{detail.run.findingCount ? ` (${detail.run.findingCount.toLocaleString()})` : ""}
        </Tabs.Trigger>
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
        {#if reviewable && detail.run.findingCount}
          <p class="border-b border-border-subtle px-(--dialog-padding) py-2.5 text-meta text-text-secondary">
            Approving changes won't resolve findings.
            <button
              class="cursor-pointer font-medium text-accent hover:underline"
              onclick={() => changeSection("findings")}
            >
              Review {countLabel(detail.run.findingCount, "finding")}
            </button>
          </p>
        {/if}
        {#if detail.mappingRevision && detail.request}
          <Disclosure
            icon={ListFilter}
            label="Rules used for this run"
            class="space-y-2 border-b border-border-subtle bg-white/2 px-(--dialog-padding) py-2.5 text-meta wrap-anywhere text-text-muted"
          >
            {#if detail.coverage}
              <p>
                {detail.coverage.incremental ? "Changed groups" : "Full libraries"}: {countLabel(
                  detail.coverage.items,
                  "item",
                )} evaluated
              </p>
            {/if}
            <div class="flex flex-wrap gap-1.5">
              {#each detail.request.memberships ?? [] as route (JSON.stringify( [route.destination, route.destinationList] ))}
                <Chip size="xs">
                  {route.sourceList} &rarr; {route.destinationList} &middot; {route.mirror ? "Mirror" : "Additions"}
                </Chip>
              {/each}
              {#each detail.request.selections ?? [] as selected (selected.data)}
                <Chip size="xs">
                  {sentenceLabel(selected.data)}: {strategies[selected.resolver].label}{selected.data === "progress"
                    ? " \u00b7 " + sentenceLabel(detail.request.progressCounting ?? "contiguous")
                    : ""}
                </Chip>
              {/each}
            </div>
            <p>Mapping revision: {detail.mappingRevision}</p>
          </Disclosure>
        {/if}
        {#if writes.length}
          <ul
            aria-label="Run changes"
            aria-busy={paging || busy}
          >
            {#each writes as write (detail.run.reviewToken + write.id)}
              <RunChange
                {write}
                {libraries}
                busy={busy || paging}
                onresolve={(action) =>
                  void perform((signal) =>
                    Api.resolveAttempt(detail.run.id, { action, write: write.id, attempt: write.attempts }, { signal }),
                  )}
                onreview={(decision) => void review(decision, write.id)}
              />
            {/each}
          </ul>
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
        {#if next}
          <Button
            size="sm"
            disabled={busy}
            class="mx-(--dialog-padding)"
            loading={paging}
            onclick={() => void loadWrites()}
          >
            Load more changes
          </Button>
        {/if}
      </Tabs.Content>
      <Tabs.Content
        flush
        value="findings"
        class="p-(--dialog-padding)"
      >
        <FindingsPanel
          runId={detail.run.id}
          revision={detail.run.findingCount}
          {directory}
          {policies}
          {onedit}
        />
      </Tabs.Content>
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
          <div class="mb-3 max-h-[24dvh] space-y-1.5 overflow-y-auto">
            <div class="space-y-1">
              <p class="text-label font-medium">{countLabel(impact.pending, "pending change")} across all pages</p>
              {#if summary}<p class="text-meta leading-relaxed text-text-secondary">{summary}</p>{/if}
            </div>
            {#if impact.entryRemovals || impact.history}
              <Notice tone="warning">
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
      <Button
        class="mr-auto"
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
          icon={CheckCheck}
          disabled={busy || paging || impact?.pending === 0 || !!impact?.entryRemovals}
          onclick={() => void review({ action: "approve" })}
        >
          Approve all changes
        </Button>
      {/if}
    </Dialog.Footer>
  {/if}
</section>
