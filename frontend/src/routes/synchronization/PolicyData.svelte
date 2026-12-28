<script lang="ts">
import CalendarDays from "@lucide/svelte/icons/calendar-days";
import ClockArrowDown from "@lucide/svelte/icons/clock-arrow-down";
import ListChecks from "@lucide/svelte/icons/list-checks";
import NotebookPen from "@lucide/svelte/icons/notebook-pen";
import Play from "@lucide/svelte/icons/play";
import Repeat2 from "@lucide/svelte/icons/repeat-2";
import Star from "@lucide/svelte/icons/star";
import { Checkbox, Chip, Panel, Select } from "@trakkin/svelte";
import type { ProgressCounting, Resolver, Rules, Selected, Selection } from "#/lib/api/generated/client.ts";
import { type DataSafeguards, type DataSupport, resolvers, selections, strategies } from "#/lib/presentation/policy.ts";

type Props = {
  chosen: Selected[];
  support: Record<Selection, DataSupport>;
  counting: ProgressCounting;
  countable: boolean;
  safeguards: DataSafeguards;
  rules: Required<Rules>;
  onselection: (data: Selection) => void;
  onresolver: (data: Selection, resolver: Resolver) => void;
  oncounting: (mode: ProgressCounting) => void;
};

let {
  chosen,
  support,
  counting,
  countable,
  safeguards,
  rules = $bindable(),
  onselection,
  onresolver,
  oncounting,
}: Props = $props();

const id = $props.id();
const icons = {
  progress: Play,
  rating: Star,
  status: ListChecks,
  dates: CalendarDays,
  completions: Repeat2,
  notes: NotebookPen,
  membership: ListChecks,
  history: ClockArrowDown,
};
const countingOptions: { value: ProgressCounting; label: string; description: string }[] = [
  { value: "contiguous", label: "Stop at the first gap", description: "If 1, 2, and 4 are complete, sync 2." },
  { value: "highest", label: "Use the highest number", description: "If 1, 2, and 4 are complete, sync 4." },
  { value: "cumulative", label: "Count completed items", description: "If 1, 2, and 4 are complete, sync 3." },
];
</script>

<div class="space-y-4">
  {#if selections.some(({ kind }) => support[kind].availability === "loading")}
    <p
      class="text-meta text-text-muted"
      role="status"
    >
      Checking libraries&hellip;
    </p>
  {/if}
  <div class="grid items-start gap-2.5 xl:grid-cols-2">
    {#each selections.filter(({ kind }) => kind !== "membership") as data (data.kind)}
      {const selected = $derived(chosen.find((item) => item.data === data.kind))}
      {const capability = $derived(support[data.kind])}
      {const enabled = $derived(capability.availability === "available")}
      {const description = $derived(capability.reason ?? data.description)}
      {const descriptionId = $derived(`${id}-${data.kind}-description`)}
      {const label = $derived(`Sync ${data.title.toLowerCase()}`)}
      {const checked = $derived(!!selected && capability.availability !== "unsupported")}
      {const Icon = $derived(icons[data.kind])}
      {const options = $derived(resolvers[data.kind])}
      {const strategy = $derived(selected && strategies[selected.resolver])}
      {const resolvable = $derived(enabled && capability.sources.capable > 1 && options.length > 1)}
      {const showCounting = $derived(data.kind === "progress" && enabled && countable)}
      {const controls = $derived(safeguards[data.kind] ?? [])}
      <Panel
        role="group"
        aria-label={data.title}
        class={[
          "min-w-0 overflow-hidden",
          data.kind === "progress" && "xl:col-span-2",
          selected && enabled && "border-accent/35",
        ]}
      >
        <div class="grid grid-cols-[auto_minmax(0,1fr)_auto] gap-x-3 p-3.5">
          <label class="col-span-full grid grid-cols-subgrid items-center">
            <span
              class={[
                "flex size-8 items-center justify-center rounded-control border",
                enabled
                  ? "border-accent/15 bg-accent/8 text-accent"
                  : "border-border-subtle bg-surface-raised text-text-disabled",
              ]}
            >
              <Icon
                size={16}
                aria-hidden="true"
              />
            </span>
            <span class="flex min-w-0 flex-col gap-0.5 sm:flex-row sm:items-center sm:gap-2.5">
              <span class={["shrink-0 text-label font-semibold", !enabled && "text-text-muted"]}>
                {data.title}
              </span>
              {#if description}<span
                  id={descriptionId}
                  class="min-w-0 wrap-anywhere text-meta leading-[var(--text-label--line-height)] text-text-muted sm:border-l sm:border-border-subtle sm:pl-2.5"
                >
                  {description}
                </span>{/if}
            </span>
            <Checkbox
              aria-label={label}
              aria-describedby={description ? descriptionId : undefined}
              {checked}
              disabled={!enabled}
              onCheckedChange={() => onselection(data.kind)}
            />
          </label>
          {#if selected && capability.availability === "unsupported"}
            <p class="col-start-2 col-end-4 mt-1 text-meta text-text-muted">This selection won't be saved.</p>
          {:else if enabled && (capability.sources.capable < capability.sources.total || capability.destinations.capable < capability.destinations.total)}
            <p class="col-start-2 col-end-4 mt-1 flex flex-wrap gap-1 text-meta text-text-muted">
              <Chip size="xs">{capability.sources.capable}/{capability.sources.total} sources</Chip>
              <Chip size="xs">{capability.destinations.capable}/{capability.destinations.total} destinations</Chip>
            </p>
          {/if}
        </div>
        {#if selected && (resolvable || showCounting || controls.length)}
          <div class="divide-y divide-border-subtle border-t border-border-subtle bg-surface-raised/60">
            {#if resolvable}
              <div class="space-y-1.5 px-3.5 py-3">
                <p class="text-meta font-medium text-text-secondary">Merge rule</p>
                <Select
                  ariaLabel={`${data.title} resolver`}
                  value={selected.resolver}
                  items={options.map((value) => ({ value, label: strategies[value].label }))}
                  onValueChange={(value) => onresolver(data.kind, value as Resolver)}
                />
                {#if strategy?.description}<p class="text-meta leading-5 text-text-muted">
                    {strategy.description}
                  </p>{/if}
              </div>
            {/if}
            {#if showCounting}
              <div class="px-3.5 py-3">
                <fieldset class="min-w-0">
                  <legend class="mb-2 text-meta font-medium text-text-secondary">Count progress with gaps</legend>
                  <div class="grid gap-1.5 md:grid-cols-3">
                    {#each countingOptions as option (option.value)}
                      <label
                        class={[
                          "flex min-w-0 cursor-pointer items-start gap-2 rounded-control border px-2.5 py-2 hover:border-border-strong",
                          counting === option.value
                            ? "border-accent/35 bg-accent/5"
                            : "border-border-subtle bg-surface-panel",
                        ]}
                      >
                        <input
                          type="radio"
                          title={option.label}
                          name="progress-counting"
                          class="mt-1 accent-accent"
                          value={option.value}
                          checked={counting === option.value}
                          onchange={() => oncounting(option.value)}
                        />
                        <span class="flex min-w-0 flex-wrap items-baseline gap-x-2 md:flex-col">
                          <span class="text-label font-medium">{option.label}</span>
                          <span class="text-meta leading-5 text-text-muted">{option.description}</span>
                        </span>
                      </label>
                    {/each}
                  </div>
                </fieldset>
              </div>
            {/if}
            {#if controls.length}
              <fieldset
                aria-label="Write safeguards"
                class="min-w-0 space-y-2 px-3.5 py-3"
              >
                {#each controls as control (control.rule)}
                  <label class="flex min-w-0 items-start gap-2.5">
                    <Checkbox
                      class="mt-0.5"
                      title={control.label}
                      checked={control.inverted ? !rules[control.rule] : rules[control.rule]}
                      onCheckedChange={(checked) => (rules[control.rule] = control.inverted ? !checked : checked)}
                    />
                    <span class="min-w-0">
                      <span class="block text-label font-medium">{control.label}</span>
                      {#if control.description}<span class="block text-meta text-text-muted">
                          {control.description}
                        </span>{/if}
                    </span>
                  </label>
                {/each}
              </fieldset>
            {/if}
          </div>
        {/if}
      </Panel>
    {/each}
  </div>
</div>
