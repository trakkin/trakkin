<script lang="ts">
import { resolve } from "$app/paths";
import BookOpen from "@lucide/svelte/icons/book-open";
import ChevronLeft from "@lucide/svelte/icons/chevron-left";
import ChevronRight from "@lucide/svelte/icons/chevron-right";
import GitMerge from "@lucide/svelte/icons/git-merge";
import { Button, Chip, Dialog, IconButton, LoadingState, MediaArtwork, Notice } from "@trakkin/svelte";
import { sentenceLabel } from "@trakkin/svelte/format";
import { catalogHref } from "#/lib/api/catalog.ts";
import { getErrorMessage } from "#/lib/api/client.ts";
import { getActivity, type Activity, type ActivityDetail } from "#/lib/api/generated/client.ts";
import { activityIconStyle, activityKindLabel, activityStyle } from "#/lib/presentation/activity.ts";
import { artworkImages } from "#/lib/presentation/artwork.ts";
import { formatInstant } from "#/lib/presentation/format.ts";
import { triggerLabel } from "#/lib/presentation/synchronization.ts";
import { sessionRequest } from "#/lib/state/session.ts";
import ActivityConnection from "#/routes/activity/ActivityConnection.svelte";
import ActivityEvidence from "#/routes/activity/ActivityEvidence.svelte";
import ActivityMetadata from "#/routes/activity/ActivityMetadata.svelte";

type Props = {
  event?: Activity;
  position: number;
  total: number;
  onselect: (index: number) => void;
  onclose: () => void;
};

let { event, position, total, onselect, onclose }: Props = $props();
let returnId: string | undefined;
let detail = $state<ActivityDetail>();
let loading = $state(false);
let error = $state("");
let revision = $state(0);

const id = $derived(event?.id);
const shown = $derived(detail?.event.id === id ? detail?.event : event);
const evidence = $derived(detail?.event.id === id ? detail?.evidence : undefined);

function close() {
  returnId = event?.id;
  onclose();
}

function move(offset: number) {
  const next = position + offset;
  if (next >= 0 && next < total) onselect(next);
}

function navigate(key: KeyboardEvent) {
  if (!event || key.altKey || key.metaKey || key.ctrlKey || key.shiftKey || key.defaultPrevented) return;
  if (key.key !== "ArrowLeft" && key.key !== "ArrowRight") return;
  key.preventDefault();
  move(key.key === "ArrowLeft" ? -1 : 1);
}

$effect(() => {
  const selected = id;
  void revision;
  detail = undefined;
  error = "";
  loading = !!selected;
  if (!selected) return;
  const request = new AbortController();
  const signal = AbortSignal.any([request.signal, sessionRequest().signal]);
  void getActivity(selected, { signal })
    .then((value) => {
      if (!signal.aborted) detail = value;
    })
    .catch((cause) => {
      if (!signal.aborted) error = getErrorMessage(cause, "Activity details could not be loaded.");
    })
    .finally(() => {
      if (!signal.aborted) loading = false;
    });
  return () => request.abort();
});
</script>

<svelte:window onkeydown={navigate} />

<Dialog.Root
  open={!!event}
  onOpenChange={(open) => {
    if (!open) close();
  }}
>
  <Dialog.Drawer
    size="lg"
    onCloseAutoFocus={(event) => {
      event.preventDefault();
      if (returnId) document.getElementById(`activity-${returnId}`)?.focus();
    }}
  >
    {#if shown}
      {const style = $derived(activityStyle(shown))}
      {const images = $derived(artworkImages(shown.artwork, "portrait"))}
      {const day = $derived(
        evidence?.kind === "event" && evidence.data.time.kind === "date" ? evidence.data.time.value : undefined,
      )}
      <Dialog.Header
        title="Activity details"
        closeLabel="Close activity details"
        onclose={close}
      >
        {#snippet actions()}
          {#if total > 1}
            <div class="control-group border-r border-border-subtle pr-1.5 text-meta text-text-muted">
              <IconButton
                label="Previous activity"
                title="Previous activity (&larr;)"
                size="xs"
                variant="ghost"
                icon={ChevronLeft}
                aria-disabled={position <= 0}
                aria-keyshortcuts="ArrowLeft"
                class="aria-disabled:cursor-default aria-disabled:opacity-45"
                onclick={() => move(-1)}
              />
              <span
                class="tabular-nums"
                aria-live="polite"
              >
                {position + 1} / {total}
              </span>
              <IconButton
                label="Next activity"
                title="Next activity (&rarr;)"
                size="xs"
                variant="ghost"
                icon={ChevronRight}
                aria-disabled={position + 1 >= total}
                aria-keyshortcuts="ArrowRight"
                class="aria-disabled:cursor-default aria-disabled:opacity-45"
                onclick={() => move(1)}
              />
            </div>
          {/if}
        {/snippet}
      </Dialog.Header>
      <Dialog.Description class="sr-only">{activityKindLabel(shown.kind)}: {shown.title}</Dialog.Description>

      {#key shown.id}
        <Dialog.Body flush>
          <section
            aria-label="Activity overview"
            class="flex items-center gap-4 border-b border-border-subtle bg-surface-raised/50 p-(--dialog-padding)"
          >
            {#if images.length}
              <MediaArtwork
                class="w-16 shrink-0 sm:w-20"
                {images}
                alt={`Artwork for ${shown.title}`}
              />
            {/if}
            <div class="grid min-w-0 gap-2 text-meta text-text-muted">
              <div class="control-group flex-wrap">
                <span class={["grid size-5 place-items-center rounded-full border", activityIconStyle[style.tone]]}>
                  <style.icon
                    size={12}
                    aria-hidden="true"
                  />
                </span>
                <span class="font-medium text-text-secondary">{activityKindLabel(shown.kind)}</span>
                {#if shown.status !== "observed"}<Chip
                    size="inline"
                    tone={style.tone}
                    status
                  >
                    {sentenceLabel(shown.status)}
                  </Chip>{/if}
              </div>
              <h2 class="text-title leading-tight font-semibold wrap-anywhere text-text-primary">{shown.title}</h2>
              <ActivityConnection
                event={shown}
                detailed
              />
              <div class="control-group flex-wrap">
                <time datetime={day ?? new Date(shown.occurredAt).toISOString()}>
                  {day ?? formatInstant(shown.occurredAt)}
                </time>
                {#if evidence?.kind === "run"}
                  <span>&middot; {triggerLabel(evidence.data.trigger)}</span>
                {:else if evidence?.kind === "event" && evidence.data.progress}<span>
                    &middot; {sentenceLabel(evidence.data.progress.axis)}
                    {evidence.data.progress.count}
                  </span>{/if}
              </div>
            </div>
          </section>
          <div class="space-y-(--section-gap) p-(--dialog-padding)">
            {#if shown.summary}<p
                class={[
                  "text-label leading-5 wrap-anywhere",
                  style.tone === "danger" || style.tone === "warning" ? "text-warning" : "text-text-secondary",
                ]}
              >
                {shown.summary}
              </p>{/if}
            {#if loading}
              <LoadingState
                inline
                label="Loading activity details&hellip;"
              />
            {:else if error}
              <Notice>
                {error}{#snippet actions()}<Button
                    size="sm"
                    onclick={() => revision++}
                  >
                    Retry
                  </Button>{/snippet}
              </Notice>
            {:else if evidence}
              <ActivityEvidence
                event={shown}
                {evidence}
              />
            {/if}
            <ActivityMetadata
              event={shown}
              {evidence}
            />
          </div>
        </Dialog.Body>
      {/key}
      {#if shown.runId || (shown.connectionId && shown.sourceId)}
        <Dialog.Footer>
          {#if shown.connectionId && shown.sourceId}
            <Button
              class="flex-1 whitespace-nowrap"
              icon={BookOpen}
              aria-label={shown.itemKey ? "Open item in catalog" : "Open library catalog"}
              href={catalogHref(shown.connectionId, shown.sourceId, shown.itemKey)}
            >
              Open in catalog
            </Button>
          {/if}
          {#if shown.runId}
            {const review = $derived(
              evidence?.kind === "run"
                ? (evidence.data.writes.review ?? 0) > 0
                : shown.status === "review" || shown.status === "awaiting_review",
            )}
            <Button
              class="flex-1 whitespace-nowrap"
              icon={GitMerge}
              aria-label={review ? "Review synchronization run" : "View synchronization run"}
              variant="primary"
              href={resolve(`synchronization?run=${encodeURIComponent(shown.runId)}`)}
            >
              {review ? "Review run" : "View run"}
            </Button>
          {/if}
        </Dialog.Footer>
      {/if}
    {/if}
  </Dialog.Drawer>
</Dialog.Root>
