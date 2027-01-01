<script lang="ts">
import Activity from "@lucide/svelte/icons/activity";
import CalendarDays from "@lucide/svelte/icons/calendar-days";
import ChevronRight from "@lucide/svelte/icons/chevron-right";
import SearchX from "@lucide/svelte/icons/search-x";
import {
  Button,
  type DateRange,
  DateRangePicker,
  EmptyState,
  LoadingState,
  PageFrame,
  PageToolbar,
  Select,
  UnavailableState,
} from "@trakkin/svelte";
import { countLabel } from "@trakkin/svelte/format";
import { listActivity, type Activity as ActivityEvent, type TimelineFilter } from "#/lib/api/generated/client.ts";
import ResultsFooter from "#/lib/components/ResultsFooter.svelte";
import { activityFilters } from "#/lib/presentation/activity.ts";
import { dateBounds } from "#/lib/presentation/date-range.ts";
import { groupByDay } from "#/lib/presentation/format.ts";
import { PagedResults } from "#/lib/state/paged-results.svelte.ts";
import ActivityDetails from "#/routes/activity/ActivityDetails.svelte";
import ActivityRow from "#/routes/activity/ActivityRow.svelte";
import GettingStarted from "#/routes/activity/GettingStarted.svelte";

let filter = $state<TimelineFilter>("highlights");
let range = $state.raw<DateRange>();
let revision = $state(0);
let selected = $state<string>();
let collapsed = $state<string[]>([]);
const timeline = new PagedResults<ActivityEvent, string>("Couldn't load activity.");
const groups = $derived(groupByDay(timeline.items, ({ occurredAt }) => occurredAt));
const visible = $derived(
  collapsed.length
    ? groups.filter((group) => !collapsed.includes(group.key)).flatMap((group) => group.items)
    : timeline.items,
);
const position = $derived(selected ? visible.findIndex((event) => event.id === selected) : -1);
const overview = $derived(!range && (filter === "highlights" || filter === "all"));

$effect(() => {
  const current = filter;
  const bounds = range && dateBounds(range);
  void revision;
  selected = undefined;
  collapsed = [];
  timeline.start(
    async (cursor, signal) => {
      const { events, nextCursor } = await listActivity({ filter: current, cursor, ...bounds }, { signal });
      return { items: events, nextCursor };
    },
    bounds ? undefined : () => (selected ? undefined : 15_000),
  );
});
</script>

<PageFrame
  title="Activity"
  refresh={{ label: "Refresh activity", loading: timeline.loading, onclick: () => revision++ }}
>
  <PageToolbar label="Activity filters">
    <div class="flex min-w-0 items-center justify-between gap-2">
      <Select
        class="min-w-0 flex-1 sm:w-48 sm:flex-none"
        ariaLabel="Activity filter"
        value={filter}
        items={[...activityFilters]}
        onValueChange={(value) => (filter = value as TimelineFilter)}
      />
      <div class="min-w-0 max-w-1/2"><DateRangePicker bind:value={range} /></div>
    </div>
  </PageToolbar>

  <div class="page-gutter min-h-0 flex-1 space-y-(--section-gap) overflow-y-auto py-(--section-gap)">
    {#if overview && groups.length}<GettingStarted />{/if}
    {#each groups as group, index (group.key)}
      {const expanded = $derived(!collapsed.includes(group.key))}
      <section aria-label={`${group.title}, ${group.date}`}>
        <h2>
          <button
            type="button"
            aria-expanded={expanded}
            aria-controls={`activity-day-${index}`}
            class="group flex w-full cursor-pointer items-center gap-2 rounded-control text-meta text-text-muted outline-none hover:text-text-secondary focus-visible:ring-2 focus-visible:ring-accent"
            onclick={() =>
              (collapsed = expanded ? [...collapsed, group.key] : collapsed.filter((key) => key !== group.key))}
          >
            <span
              class="grid size-5 place-items-center rounded-control border border-accent/15 bg-accent/5 text-accent"
            >
              <CalendarDays
                size={12}
                aria-hidden="true"
              />
            </span>
            <span class="text-label font-semibold text-text-primary">{group.title}</span>
            <span>{group.date}</span>
            <span
              class="h-px flex-1 bg-border-subtle"
              aria-hidden="true"
            ></span>
            <span class="tabular-nums">{countLabel(group.items.length, "event")}</span>
            <ChevronRight
              size={14}
              class="transition-transform group-aria-expanded:rotate-90"
              aria-hidden="true"
            />
          </button>
        </h2>
        <ol
          id={`activity-day-${index}`}
          hidden={!expanded}
          class="mt-3 space-y-2"
        >
          {#each group.items as event (event.id)}
            <ActivityRow
              {event}
              selected={selected === event.id}
              oninspect={() => (selected = event.id)}
            />
          {/each}
        </ol>
      </section>
    {:else}
      {#if timeline.loading}
        <LoadingState label="Loading activity&hellip;" />
      {:else if timeline.error}
        <UnavailableState
          title="Activity unavailable"
          description={timeline.error}
          onretry={() => revision++}
        />
      {:else}
        {#snippet empty()}
          <EmptyState
            icon={overview ? Activity : SearchX}
            description={range
              ? "Try a different date range or clear the dates."
              : overview
                ? "Scan a library or run a sync policy to see what changed."
                : "Try another filter or view the full timeline."}
            title={!overview ? "No matching activity" : filter === "all" ? "No activity" : "No highlights"}
          >
            {#snippet actions()}
              {#if range}
                <Button
                  size="sm"
                  onclick={() => (range = undefined)}
                >
                  Clear dates
                </Button>
              {:else if filter !== "all"}
                <Button
                  size="sm"
                  onclick={() => (filter = "all")}
                >
                  View all activity
                </Button>
              {/if}
            {/snippet}
          </EmptyState>
        {/snippet}
        {#if overview}<GettingStarted {empty} />{:else}{@render empty()}{/if}
      {/if}
    {/each}
    {#if groups.length}
      <ResultsFooter
        results={timeline}
        loadingLabel="Loading activity&hellip;"
        moreLabel="Load older activity"
      />
    {/if}
  </div>
</PageFrame>

<ActivityDetails
  event={visible[position]}
  {position}
  total={visible.length}
  onselect={(index) => (selected = visible[index].id)}
  onclose={() => (selected = undefined)}
/>
