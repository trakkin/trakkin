<script lang="ts">
import { beforeNavigate, goto } from "$app/navigation";
import CalendarClock from "@lucide/svelte/icons/calendar-clock";
import Layers from "@lucide/svelte/icons/layers";
import Save from "@lucide/svelte/icons/save";
import Workflow from "@lucide/svelte/icons/workflow";
import { AlertDialog, Button, Notice, SectionHeading, TextInput } from "@trakkin/svelte";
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
let discard = $state<() => void>();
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
      data.some((kind) => kind !== "notes") && profile.capabilityProfiles.some(({ creatable }) => creatable),
  ),
);
const warnings = $derived(
  destinations.flatMap(({ id, profile, data }) => {
    const { fields, descriptions } = indirectEffects(data, rules, profile);
    const name = directory.sources.find(({ source }) => source.id === id)?.source.displayName ?? id;
    return fields.length ? [{ id, name, fields, descriptions }] : [];
  }),
);
const routeName = $derived.by(() => {
  const names = (ids: string[]) =>
    ids
      .map((id) => directory.sources.find(({ source }) => source.id === id))
      .filter((entry) => entry !== undefined)
      .map(({ connection, source }) => `${connection.displayName} ${source.displayName}`)
      .join(", ");
  if (!routeReady) return "";
  const sources = sourceOrder.filter((id) => draft.request.sources.includes(id));
  return `${names(sources)} \u2192 ${names(draft.request.destinations)}`.slice(0, 160);
});
const sourceMissing = $derived(attempted && !draft.request.sources.length);
const destinationMissing = $derived(attempted && !draft.request.destinations.length);
const dataMissing = $derived(attempted && routeReady && !checking && !effective.length && !memberships.length);
const scheduleProblem = $derived.by(() => {
  if (!attempted || draft.schedule.kind !== "cron") return "";
  const { expression } = draft.schedule;
  return rejectedCron?.expression === expression ? rejectedCron.message : cronFieldCountError(expression);
});

const baseline = untrack(snapshot);
const dirty = $derived(snapshot() !== baseline);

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

function snapshot() {
  const sources = sourceOrder.filter((id) => draft.request.sources.includes(id));
  return JSON.stringify({ ...draft, request: { ...draft.request, sources, memberships, rules, selections: chosen } });
}

export function cancel() {
  if (busy) return;
  if (dirty) discard = oncancel;
  else oncancel();
}

beforeNavigate((navigation) => {
  if (navigation.willUnload) {
    if (dirty || busy) navigation.cancel();
    return;
  }
  if (busy) return navigation.cancel();
  if (!dirty) {
    if (navigation.to?.url.pathname === navigation.from?.url.pathname) oncancel();
    return;
  }
  navigation.cancel();
  discard = async () => {
    oncancel();
    await tick();
    if (navigation.type === "popstate") history.go(navigation.delta);
    else if (navigation.to) await goto(navigation.to.url);
  };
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
  if (scheduleProblem || sourceMissing || destinationMissing || dataMissing) {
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
      name: snapshot.name.trim() || routeName,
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
  class="flex h-full min-h-0 flex-col"
  bind:this={form}
  novalidate
  onsubmit={(event) => {
    event.preventDefault();
    void save();
  }}
>
  <div class="page-gutter min-h-0 flex-1 space-y-5 overflow-y-auto py-4 sm:py-5">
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
        bind:reviewRemovals={rules.reviewRemovals}
        bind:createEntries={rules.createEntries}
        {canCreate}
        {sourceMissing}
        {destinationMissing}
        ontoggle={toggle}
        onreorder={(order) => (reorderedSources = order)}
      />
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
        <PolicyMemberships
          {directory}
          {profiles}
          sources={draft.request.sources}
          destinations={draft.request.destinations}
          review={draft.review}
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
        {#if warnings.length}
          <Notice
            tone="warning"
            class="items-start [&>svg]:mt-0.5"
          >
            <p class="font-medium">Other data that may change</p>
            <ul class="mt-1.5 space-y-2 text-meta text-text-secondary">
              {#each warnings as warning (warning.id)}
                <li class="space-y-0.5">
                  <p>
                    <strong class="font-medium text-text-primary">{warning.name}</strong> &middot; {warning.fields.join(
                      ", ",
                    )}
                  </p>
                  {#each warning.descriptions as description}
                    <p>{warning.name} {description}</p>
                  {/each}
                </li>
              {/each}
            </ul>
            <p class="mt-1.5 text-meta text-text-secondary">A lock on any of these fields can block the change.</p>
          </Notice>
        {/if}
      {:else}
        <p class="text-label text-text-muted">Choose a source and a destination to see available data.</p>
      {/if}
    </section>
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
        placeholder={routeName}
      />
    </div>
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
  </div>
  {#if error}<Notice banner>{error}</Notice>{/if}
  <footer
    class="page-gutter flex shrink-0 flex-wrap items-center justify-between gap-2 border-t border-border-subtle bg-surface-panel py-3"
  >
    <span
      role="status"
      class="min-w-0 flex-1 text-meta text-text-muted"
    >
      {#if checking}Checking libraries&hellip;
      {:else if dirty}Unsaved changes
      {:else if !draft.enabled}On demand
      {:else if draft.review}Review required
      {:else}Automatic writes{/if}
    </span>
    <Button
      type="button"
      size="sm"
      variant="ghost"
      disabled={busy}
      onclick={cancel}
    >
      Cancel
    </Button>
    <Button
      type="submit"
      size="sm"
      variant="primary"
      loading={busy}
      icon={Save}
      disabled={checking}
    >
      Save policy
    </Button>
  </footer>
</form>

<AlertDialog.Root
  open={!!discard}
  onOpenChange={(open) => {
    if (!open) discard = undefined;
  }}
>
  <AlertDialog.Confirm
    title="Discard policy changes?"
    confirmLabel="Discard changes"
    busy={false}
    onconfirm={() => discard?.()}
  >
    Your edits to this policy haven't been saved.
  </AlertDialog.Confirm>
</AlertDialog.Root>
