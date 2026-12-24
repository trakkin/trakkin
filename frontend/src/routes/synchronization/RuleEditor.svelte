<script lang="ts">
import CalendarClock from "@lucide/svelte/icons/calendar-clock";
import Layers from "@lucide/svelte/icons/layers";
import Workflow from "@lucide/svelte/icons/workflow";
import { Button, Checkbox, Notice, SectionHeading, TextInput } from "@trakkin/svelte";
import { tick, untrack } from "svelte";
import { ApiRequestError, getErrorMessage } from "#/lib/api/client.ts";
import { profile, type PolicyDraft, type Resolver, type Selected, type Selection } from "#/lib/api/generated/client.ts";
import { policy } from "#/lib/api/generated/policy.ts";
import type { SourceDirectory } from "#/lib/api/source-directory.ts";
import { cronFieldCountError } from "#/lib/presentation/policy-schedule.ts";
import {
  dataSafeguards,
  dataSupport,
  indirectEffects,
  type DataSupport,
  type ProfileResults,
  resolvers,
  selections,
} from "#/lib/presentation/policy.ts";
import { sessionRequest } from "#/lib/state/session.ts";
import PolicyData from "#/routes/synchronization/PolicyData.svelte";
import PolicyMemberships from "#/routes/synchronization/PolicyMemberships.svelte";
import PolicyRoute from "#/routes/synchronization/PolicyRoute.svelte";
import PolicySchedule from "#/routes/synchronization/PolicySchedule.svelte";

type Props = {
  directory: SourceDirectory;
  initial?: PolicyDraft;
  onsave: (value: PolicyDraft) => Promise<void>;
  oncancel: () => void;
};

let { directory, initial, onsave, oncancel }: Props = $props();

let draft = $state<PolicyDraft>(
  untrack(() =>
    structuredClone(
      $state.snapshot(initial) ?? {
        enabled: true,
        name: "",
        review: true,
        schedule: { kind: "manual" },
        request: {
          sources: [],
          destinations: [],
          progressCounting: policy.progressCounting,
          selections: [...policy.selections],
        },
      },
    ),
  ),
);
const initialRoute = untrack(() => ({
  sources: [...draft.request.sources],
  destinations: [...draft.request.destinations],
}));
let reorderedSources = $state<string[]>();
const libraryIds = $derived(directory.sources.map(({ source }) => source.id));
const sourceOrder = $derived.by(() => {
  const ids = [...new Set([...libraryIds, ...initialRoute.sources, ...draft.request.sources])];
  if (reorderedSources) return [...new Set([...reorderedSources, ...ids])];
  const prioritized = new Set(initialRoute.sources);
  let position = 0;
  return ids.map((id) => (prioritized.has(id) ? initialRoute.sources[position++] : id));
});
const destinationOrder = $derived([
  ...new Set([...libraryIds, ...initialRoute.destinations, ...draft.request.destinations]),
]);

let rules = $state(untrack(() => ({ ...policy.rules, ...draft.request.rules })));
let chosen = $state<Selected[]>(untrack(() => $state.snapshot(draft.request.selections) ?? [...policy.selections]));
let profiles = $state<ProfileResults>({});
let revision = $state(0);
let error = $state("");
let busy = $state(false);
let attempted = $state(false);
let rejectedCron = $state<{ expression: string; message: string }>();
let form = $state<HTMLFormElement>();
const id = $props.id();

const routeReady = $derived(draft.request.sources.length > 0 && draft.request.destinations.length > 0);
const support = $derived(
  Object.fromEntries(
    selections.map(({ kind }) => [
      kind,
      dataSupport(kind, draft.request.sources, draft.request.destinations, profiles),
    ]),
  ) as Record<Selection, DataSupport>,
);
const selectedIds = $derived([...draft.request.sources, ...draft.request.destinations]);
const checking = $derived(selectedIds.some((id) => profiles[id] === undefined));
const unavailable = $derived(selectedIds.some((id) => profiles[id] === "unavailable"));
const effective = $derived(chosen.filter(({ data }) => ["available", "unknown"].includes(support[data].availability)));
const memberships = $derived(draft.request.memberships ?? []);
const activeData = $derived(
  chosen.filter(({ data }) => support[data].availability === "available").map(({ data }) => data),
);
const destinations = $derived(
  draft.request.destinations.flatMap((id) => {
    const profile = profiles[id];
    if (!profile || profile === "unavailable") return [];
    const data = [...activeData];
    if (memberships.some((route) => route.destination === id)) data.push("membership");
    return [{ id, profile, data }];
  }),
);
const writableFields = $derived(
  destinations.flatMap(({ profile }) =>
    profile.capabilityProfiles.flatMap(({ fields }) => fields.filter(({ writable }) => writable)),
  ),
);
const countable = $derived(writableFields.some(({ field }) => field.kind === "progress"));
const safeguards = $derived(dataSafeguards(activeData, writableFields));
const canCreate = $derived(
  destinations.some(
    ({ data, profile }) =>
      data.some((kind) => kind !== "history" && kind !== "notes") &&
      profile.capabilityProfiles.some(({ creatable }) => creatable),
  ),
);
const warnings = $derived(
  destinations.flatMap(({ id, profile, data }) => {
    const { fields, descriptions } = indirectEffects(data, rules, profile);
    const name = directory.sources.find(({ source }) => source.id === id)?.source.displayName ?? id;
    return fields.length ? [{ id, name, fields, descriptions }] : [];
  }),
);
const nameMissing = $derived(attempted && !draft.name.trim());
const sourceMissing = $derived(attempted && !draft.request.sources.length);
const destinationMissing = $derived(attempted && !draft.request.destinations.length);
const dataMissing = $derived(attempted && routeReady && !checking && !effective.length && !memberships.length);
const scheduleProblem = $derived.by(() => {
  if (!attempted || draft.schedule.kind !== "cron") return "";
  const { expression } = draft.schedule;
  return rejectedCron?.expression === expression ? rejectedCron.message : cronFieldCountError(expression);
});

$effect(() => {
  const ids = selectedIds;
  void revision;
  const cached = untrack(() => new Set(ids.filter((id) => profiles[id] !== undefined)));
  const request = new AbortController();
  const signal = AbortSignal.any([request.signal, sessionRequest().signal]);
  for (const id of ids.filter((id) => !cached.has(id))) {
    void profile(id, { signal })
      .then((result) => {
        if (!signal.aborted) profiles[id] = result;
      })
      .catch(() => {
        if (!signal.aborted) profiles[id] = "unavailable";
      });
  }
  return () => request.abort();
});

function retry() {
  for (const id of selectedIds) if (profiles[id] === "unavailable") delete profiles[id];
  revision++;
}

function toggle(role: "sources" | "destinations", id: string) {
  const values = draft.request[role];
  const opposite = role === "sources" ? draft.request.destinations : draft.request.sources;
  if (opposite.includes(id)) return;
  if (values.includes(id)) {
    draft.request[role] = values.filter((value) => value !== id);
    draft.request.memberships = memberships.filter((route) => route.source !== id && route.destination !== id);
  } else draft.request[role] = [...values, id];
}

function select(data: Selection) {
  if (support[data].availability !== "available") return;
  chosen = chosen.some((value) => value.data === data)
    ? chosen.filter((value) => value.data !== data)
    : [...chosen, { data, resolver: resolvers[data][0] }];
}

function resolve(data: Selection, resolver: Resolver) {
  const selected = chosen.find((value) => value.data === data);
  if (selected && resolvers[data].includes(resolver)) selected.resolver = resolver;
}

async function focusInvalid() {
  await tick();
  form?.querySelector<HTMLElement>('[aria-invalid="true"], [data-invalid="true"]')?.focus();
}

async function save() {
  if (busy) return;
  attempted = true;
  error = "";
  if (nameMissing || scheduleProblem || sourceMissing || destinationMissing || dataMissing) {
    await focusInvalid();
    return;
  }
  if (checking) return;
  const snapshot = $state.snapshot(draft);
  busy = true;
  try {
    const selectedSources = new Set(snapshot.request.sources);
    await onsave({
      ...snapshot,
      name: snapshot.name.trim(),
      request: {
        ...snapshot.request,
        sources: sourceOrder.filter((id) => selectedSources.has(id)),
        rules: $state.snapshot(rules),
        selections: $state.snapshot(effective),
      },
    });
  } catch (cause) {
    const problem =
      cause instanceof ApiRequestError
        ? cause.fieldProblems.find(({ path }) => path === "schedule.expression")
        : undefined;
    if (problem && snapshot.schedule.kind === "cron") {
      rejectedCron = { expression: snapshot.schedule.expression, message: problem.message };
      await focusInvalid();
    } else {
      error = getErrorMessage(cause, "Could not save the policy.");
    }
  } finally {
    busy = false;
  }
}
</script>

<form
  class="space-y-5"
  bind:this={form}
  novalidate
  onsubmit={(event) => {
    event.preventDefault();
    void save();
  }}
>
  <div class="flex flex-wrap items-end gap-3">
    <div class="w-full space-y-1.5 sm:max-w-md">
      <label
        for={`${id}-name`}
        class="block text-label font-medium"
      >
        Policy name
      </label>
      <TextInput
        id={`${id}-name`}
        bind:value={draft.name}
        maxlength={160}
        required
        aria-invalid={nameMissing}
        aria-describedby={nameMissing ? `${id}-name-required` : undefined}
      />
      {#if nameMissing}<p
          class="text-meta text-danger"
          id={`${id}-name-required`}
        >
          Enter a policy name.
        </p>{/if}
    </div>
  </div>
  <section
    aria-labelledby={`${id}-schedule-heading`}
    class="min-w-0 space-y-2.5"
  >
    <SectionHeading
      id={`${id}-schedule-heading`}
      icon={CalendarClock}
    >
      When to run
    </SectionHeading>
    <PolicySchedule
      bind:schedule={draft.schedule}
      bind:enabled={draft.enabled}
      bind:review={draft.review}
      problem={scheduleProblem}
    />
  </section>
  <section
    aria-labelledby={`${id}-route-heading`}
    class="min-w-0 space-y-2.5"
  >
    <SectionHeading
      id={`${id}-route-heading`}
      icon={Workflow}
    >
      Route
    </SectionHeading>
    <PolicyRoute
      {directory}
      {sourceOrder}
      {destinationOrder}
      sources={draft.request.sources}
      destinations={draft.request.destinations}
      bind:createEntries={rules.createEntries}
      {canCreate}
      {sourceMissing}
      {destinationMissing}
      ontoggle={toggle}
      onreorder={(order) => (reorderedSources = order)}
    />
    <label class="flex items-center gap-2 text-label">
      <Checkbox
        checked={rules.reviewRemovals}
        onCheckedChange={(v) => (rules.reviewRemovals = v)}
      />
      Review confirmed removals
    </label>
    <p class="text-meta text-text-muted">
      Off by default. With one source, a verified removal can be proposed for a matching library entry. Each removal
      requires confirmation. Provider activity and history may be permanent.
    </p>
  </section>
  <section
    aria-labelledby={`${id}-data-heading`}
    data-invalid={dataMissing}
    aria-describedby={dataMissing ? `${id}-data-required` : undefined}
    tabindex="-1"
    class="min-w-0 space-y-2.5 rounded-control outline-offset-4 data-[invalid=true]:outline data-[invalid=true]:outline-danger/60"
  >
    <SectionHeading
      id={`${id}-data-heading`}
      icon={Layers}
    >
      Data
    </SectionHeading>
    {#if dataMissing}<p
        class="text-meta text-danger"
        id={`${id}-data-required`}
      >
        Select at least one available data type.
      </p>{/if}
    {#if routeReady}
      {#each warnings as warning (warning.id)}
        <div class="space-y-1 border-l-2 border-warning/40 pl-3 text-meta wrap-anywhere">
          <p class="text-warning">
            {warning.name} may also change: {warning.fields.join(", ")}. A lock on any of these fields can block the
            change.
          </p>
          {#each warning.descriptions as description}
            <p class="text-text-secondary">{warning.name} {description}</p>
          {/each}
        </div>
      {/each}
      <PolicyMemberships
        {directory}
        {profiles}
        sources={draft.request.sources}
        destinations={draft.request.destinations}
        routes={memberships}
        onroutes={(routes) => (draft.request.memberships = routes)}
      />
      <PolicyData
        {chosen}
        {support}
        {countable}
        {safeguards}
        bind:rules
        counting={draft.request.progressCounting ?? policy.progressCounting}
        onselection={select}
        onresolver={resolve}
        oncounting={(mode) => (draft.request.progressCounting = mode)}
      />
    {:else}
      <p class="text-label text-text-muted">Choose a source and a destination to see available data.</p>
    {/if}
  </section>
  {#if unavailable}
    <Notice tone="warning">
      Trakkin couldn't check what some libraries support. Your selections haven't changed.
      {#snippet actions()}<Button
          size="sm"
          variant="ghost"
          onclick={retry}
        >
          Retry
        </Button>{/snippet}
    </Notice>
  {/if}
  {#if error}<Notice>{error}</Notice>{/if}
  <footer class="flex flex-wrap items-center justify-between gap-2 border-t border-border-subtle py-3">
    <Button
      type="button"
      size="sm"
      variant="ghost"
      disabled={busy}
      onclick={oncancel}
    >
      Cancel
    </Button>
    <div class="flex flex-wrap items-center gap-x-3 gap-y-2">
      {#if attempted && routeReady && checking}<span
          role="status"
          class="text-meta text-text-muted"
        >
          Checking libraries&hellip;
        </span>{/if}
      <Button
        type="submit"
        size="sm"
        variant="primary"
        disabled={busy}
      >
        {busy ? "Saving\u2026" : "Save policy"}
      </Button>
    </div>
  </footer>
</form>
