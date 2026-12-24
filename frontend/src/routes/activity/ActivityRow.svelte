<script lang="ts">
import ChevronRight from "@lucide/svelte/icons/chevron-right";
import { Chip, MediaArtwork } from "@trakkin/svelte";
import type { Activity } from "#/lib/api/generated/client.ts";
import { activityIconStyle, activityKindLabel, activityStyle } from "#/lib/presentation/activity.ts";
import { artworkImages } from "#/lib/presentation/artwork.ts";
import { sentenceLabel } from "#/lib/presentation/format.ts";
import ActivityConnection from "#/routes/activity/ActivityConnection.svelte";

type Props = {
  event: Activity;
  selected: boolean;
  oninspect: () => void;
};

let { event, selected, oninspect }: Props = $props();
const style = $derived(activityStyle(event));
const date = $derived(new Date(event.occurredAt));
const images = $derived(artworkImages(event.artwork, "portrait"));
</script>

<li
  class="group/event grid grid-cols-[2rem_1.25rem_minmax(0,1fr)] items-center gap-1.5 sm:grid-cols-[4.5rem_1.5rem_minmax(0,1fr)] sm:gap-2.5"
>
  <time
    class="text-right text-[11px] text-text-muted tabular-nums sm:text-meta"
    datetime={date.toISOString()}
    title={date.toLocaleString()}
  >
    <span class="hidden sm:inline">{date.toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" })}</span>
    <span class="sm:hidden">
      {date.toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit", hourCycle: "h23" })}
    </span>
  </time>
  <span
    aria-hidden="true"
    class="relative grid self-stretch place-items-center before:absolute before:-inset-y-1 before:w-px before:bg-border-strong group-first/event:before:top-1/2 group-last/event:before:bottom-1/2"
  >
    <span class="relative rounded-full bg-surface-workspace ring-3 ring-surface-workspace">
      <span class={["grid size-5 place-items-center rounded-full border sm:size-6", activityIconStyle[style.tone]]}>
        <style.icon size={12} />
      </span>
    </span>
  </span>
  <button
    id={`activity-${event.id}`}
    type="button"
    aria-label={`View activity: ${event.title}`}
    aria-haspopup="dialog"
    data-selected={selected}
    class="@container flex min-w-0 cursor-pointer items-center gap-2 rounded-panel border border-border-subtle bg-surface-raised/55 p-2 text-left outline-none hover:border-border-strong hover:bg-surface-selected focus-visible:ring-2 focus-visible:ring-accent data-[selected=true]:border-accent/30 data-[selected=true]:bg-surface-raised sm:gap-3 sm:px-3"
    onclick={oninspect}
  >
    {#if images.length}<MediaArtwork
        frame="thumbnail"
        class="w-8 shrink-0 @sm:w-9"
        {images}
      />{/if}
    <div
      class="flex min-w-0 flex-1 flex-wrap items-center gap-x-1.5 gap-y-0.5 @sm:grid @sm:grid-cols-[minmax(0,1fr)_auto] @sm:gap-x-3"
    >
      <div
        class="col-start-1 flex min-w-0 basis-full flex-wrap items-center gap-x-1.5 text-meta text-text-muted @[15rem]:flex-nowrap"
      >
        {#if event.connectionName || event.sourceName}
          <ActivityConnection {event} />
          <span
            aria-hidden="true"
            class="hidden @[15rem]:inline"
          >
            &middot;
          </span>
        {/if}
        <span class="shrink-0 @max-[15rem]:basis-full">{activityKindLabel(event.kind)}</span>
      </div>
      <h3 class="col-start-1 min-w-0 text-label font-semibold wrap-anywhere text-text-primary">{event.title}</h3>
      {#if event.status !== "observed"}
        <Chip
          class="@sm:col-start-2 @sm:row-span-3 @sm:row-start-1"
          size="inline"
          tone={style.tone}
          status
        >
          {sentenceLabel(event.status)}
        </Chip>
      {/if}
      {#if event.summary}<p
          class="col-start-1 line-clamp-2 basis-full text-meta leading-4.5 wrap-anywhere text-text-secondary"
        >
          {event.summary}
        </p>{/if}
    </div>
    <ChevronRight
      size={14}
      class="shrink-0 text-text-muted"
      aria-hidden="true"
    />
  </button>
</li>
