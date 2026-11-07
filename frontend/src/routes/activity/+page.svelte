<script lang="ts">
import { listActivity, type Activity as ActivityEvent, type TimelineFilter } from "$/lib/api/generated/client";
import { PagedResults } from "$/lib/api/paged-results.svelte";
import ResultsFooter from "$/lib/components/ResultsFooter.svelte";
import { activityFilters, activityGroups } from "$/lib/presentation/activity";
import { countLabel } from "$/lib/presentation/format";
import ActivityDetails from "$/routes/activity/ActivityDetails.svelte";
import ActivityRow from "$/routes/activity/ActivityRow.svelte";
import { Activity, CalendarDays, SearchX } from "@lucide/svelte";
import { Button, EmptyState, LoadingState, PageFrame, PageToolbar, Select, UnavailableState } from "@trakkin/svelte";

let filter = $state<TimelineFilter>("highlights");
let revision = $state(0);
let selected = $state<string>();
const timeline = new PagedResults<ActivityEvent, string>("Activity could not be loaded.");
const groups = $derived(activityGroups(timeline.items));
const overview = $derived(filter === "highlights" || filter === "all");

$effect(() => {
  const current = filter;
  void revision;
  selected = undefined;
  timeline.start(async (cursor, signal) => {
    const { events, nextCursor } = await listActivity({ filter: current, cursor }, { signal });
    return { items: events, nextCursor };
  });
});
</script>

<PageFrame
  title="Activity"
  refresh={{ label: "Refresh activity", busy: timeline.loading, onclick: () => revision++ }}
>
  <PageToolbar label="Activity filters">
    <Select
      class="sm:w-48"
      ariaLabel="Activity filter"
      value={filter}
      items={[...activityFilters]}
      onValueChange={(value) => (filter = value as TimelineFilter)}
    />
  </PageToolbar>

  <div class="page-gutter min-h-0 flex-1 space-y-5 overflow-y-auto py-4 sm:py-5">
    {#each groups as group (group.key)}
      <section aria-label={`${group.title}, ${group.date}`}>
        <h2 class="flex items-center gap-2 text-meta text-text-muted">
          <span class="grid size-5 place-items-center rounded-control border border-accent/15 bg-accent/5 text-accent"
            ><CalendarDays
              size={12}
              aria-hidden="true"
            /></span
          >
          <span class="text-label font-semibold text-text-primary">{group.title}</span>
          <span>{group.date}</span>
          <span
            class="h-px flex-1 bg-border-subtle"
            aria-hidden="true"
          ></span>
          <span class="tabular-nums">{countLabel(group.events.length, "event")}</span>
        </h2>
        <ol class="mt-2.5 space-y-2">
          {#each group.events as event (event.id)}
            <ActivityRow
              {event}
              selected={selected === event.id}
              oninspect={() => (selected = event.id)}
            />
          {/each}
        </ol>
      </section>
    {:else}
      {#if timeline.loading}<LoadingState label="Loading activity&hellip;" />
      {:else if timeline.error}<UnavailableState
          title="Activity unavailable"
          message={timeline.error}
          retry={() => revision++}
        />
      {:else}
        <EmptyState
          icon={overview ? Activity : SearchX}
          description={overview
            ? "Scan a library or run a sync policy to see what changed."
            : "Try another filter or view the full timeline."}
          title={!overview ? "No matching activity" : filter === "all" ? "No activity yet" : "No highlights yet"}
        >
          {#snippet actions()}
            {#if filter !== "all"}<Button
                size="sm"
                onclick={() => (filter = "all")}>View all activity</Button
              >{/if}
          {/snippet}
        </EmptyState>
      {/if}
    {/each}
    {#if groups.length}<ResultsFooter
        results={timeline}
        loadingLabel="Loading activity&hellip;"
        moreLabel="Earlier activity"
      />{/if}
  </div>
</PageFrame>

<ActivityDetails
  event={timeline.items.find((event) => event.id === selected)}
  onclose={() => (selected = undefined)}
/>
