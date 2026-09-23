<script lang="ts">
import { getErrorMessage } from "$/lib/api/client";
import * as Api from "$/lib/api/generated/client";
import { latestRequest } from "$/lib/api/latest-request";
import { abortableDelay } from "$/lib/api/polling";
import type { SourceDirectory } from "$/lib/api/source-directory";
import RunChange from "$/routes/synchronization/RunChange.svelte";
import { CheckCheck, GitCompare } from "@lucide/svelte";
import { Button, Dialog, EmptyState, LoadingState, Notice, Panel, SectionHeading } from "@trakkin/svelte";
import { onDestroy } from "svelte";

type Props = {
  detail: Api.RunDetail;
  directory: SourceDirectory;
  onupdate: (detail: Api.RunDetail) => void;
};

let { detail, directory, onupdate }: Props = $props();
let busy = $state(false);
let error = $state("");
const runId = $derived(detail.run.id);
const preparing = $derived(detail.run.status === "queued" || detail.run.status === "planning");
const active = $derived(preparing || detail.run.status === "applying");
const reviewable = $derived(detail.run.writeCount > 0 && detail.run.status === "awaiting_review");
let unmatched = $state.raw<Api.Unmatched[]>([]);
const libraries = $derived(
  new Map([...directory.sources, ...directory.unavailable].map((entry) => [entry.source.id, entry])),
);
let extra = $state.raw<Api.WritesPage>();
let paging = $state(false);
const writes = $derived([...detail.writes, ...(extra?.writes ?? [])]);
const next = $derived(extra ? extra.nextCursor : detail.nextWriteCursor);
const pages = latestRequest();
const commands = latestRequest();

onDestroy(pages.cancel);
onDestroy(commands.cancel);

$effect(() => {
  if (preparing) return;
  const request = new AbortController();
  const { signal } = request;
  Api.listUnmatched(runId, { signal }).then(
    (titles) => (unmatched = titles),
    (cause) => {
      if (!signal.aborted) error = getErrorMessage(cause, "Could not load the titles without a match.");
    },
  );
  return () => request.abort();
});

async function loadWrites(refresh = false) {
  const signal = pages.start();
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
  const signal = request.signal;
  void (async () => {
    try {
      await abortableDelay(700, signal);
      const current = await Api.run(id, { signal });
      if (!signal.aborted) update(current, current.run.status !== status);
    } catch (cause) {
      if (!signal.aborted) error = getErrorMessage(cause, "Could not refresh the run.");
    }
  })();
  return () => request.abort();
});

async function perform(action: (signal: AbortSignal) => Promise<Api.RunDetail>) {
  if (busy) return;
  const signal = commands.start();
  busy = true;
  error = "";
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
  <div class="min-h-0 flex-1 overflow-y-auto overscroll-contain pb-3">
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
        onclick={() => void loadWrites()}>Load more changes</Button
      >
    {/if}
    {#if unmatched.length}
      <div class="p-(--dialog-padding)">
        <SectionHeading class="mb-2">Without a match</SectionHeading>
        <Panel>
          <ul
            aria-label="Without a match"
            class="divide-y divide-border-subtle"
          >
            {#each unmatched as { key, title, count } (key)}
              <li class="px-4 py-3">
                {title}
                {#if count > 1}<span class="text-text-muted">{count} items</span>{/if}
              </li>
            {/each}
          </ul>
        </Panel>
      </div>
    {/if}
  </div>
  {#if error}
    <Notice
      banner
      tone="warning"
      >{error}
      {#snippet actions()}<Button
          size="sm"
          disabled={busy}
          onclick={() => void perform((signal) => Api.run(detail.run.id, { signal }))}>Reload run</Button
        >{/snippet}
    </Notice>
  {/if}
  {#if active || reviewable}
    <Dialog.Footer>
      <Button
        class="mr-auto"
        variant="ghost"
        disabled={busy}
        onclick={() =>
          void perform(async (signal) => {
            await Api.cancel(detail.run.id, { signal });
            return Api.run(detail.run.id, { signal });
          })}>Cancel run</Button
      >
      {#if reviewable}
        <Button
          variant="primary"
          icon={CheckCheck}
          disabled={busy || paging}
          onclick={() => void review({ action: "approve" })}>Approve all changes</Button
        >
      {/if}
    </Dialog.Footer>
  {/if}
</section>
