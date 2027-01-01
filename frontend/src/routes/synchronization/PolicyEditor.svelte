<script lang="ts">
import { beforeNavigate, goto } from "$app/navigation";
import CalendarClock from "@lucide/svelte/icons/calendar-clock";
import Layers from "@lucide/svelte/icons/layers";
import Workflow from "@lucide/svelte/icons/workflow";
import { AlertDialog, Button, Field, Notice, SectionHeading, TextInput } from "@trakkin/svelte";
import { getAbortSignal, tick, untrack } from "svelte";
import { getErrorMessage } from "#/lib/api/client.ts";
import {
  getProfile,
  type Channel,
  type ChannelRule,
  type PolicyDraft,
  type Resolver,
} from "#/lib/api/generated/client.ts";
import { policy } from "#/lib/api/generated/policy.ts";
import type { LibraryDirectory } from "#/lib/api/library-directory.ts";
import { libraryName } from "#/lib/presentation/connections.ts";
import {
  channels,
  channelSafeguards,
  channelSupport,
  indirectEffects,
  resolvers,
  type ChannelSupport,
  type ProfileResults,
} from "#/lib/presentation/policy.ts";
import PolicyChannels from "#/routes/synchronization/PolicyChannels.svelte";
import PolicyMemberships from "#/routes/synchronization/PolicyMemberships.svelte";
import PolicyRoute from "#/routes/synchronization/PolicyRoute.svelte";
import PolicyRunOptions from "#/routes/synchronization/PolicyRunOptions.svelte";

type Props = {
  directory: LibraryDirectory;
  initial?: PolicyDraft;
  editing: boolean;
  onsave: (value: PolicyDraft) => Promise<void>;
  oncancel: () => void;
};

let { directory, initial, editing, onsave, oncancel }: Props = $props();

const id = $props.id();
let draft = $state<PolicyDraft>(
  untrack(() =>
    structuredClone(
      $state.snapshot(initial) ?? {
        enabled: true,
        name: "",
        review: true,
        route: {
          sources: [],
          destinations: [],
          progressCounting: policy.progressCounting,
          channels: [...policy.channels],
        },
      },
    ),
  ),
);
const initialRoute = untrack(() => ({
  sources: [...draft.route.sources],
  destinations: [...draft.route.destinations],
}));
let reorderedSources = $state<string[]>();
let rules = $state(untrack(() => ({ ...policy.rules, ...draft.route.rules })));
let chosen = $state<ChannelRule[]>(untrack(() => $state.snapshot(draft.route.channels) ?? [...policy.channels]));
let profiles = $state<ProfileResults>({});
let revision = $state(0);
let error = $state("");
let busy = $state(false);
let discard = $state<() => void>();
let attempted = $state(false);
let form = $state<HTMLFormElement>();
const libraryIds = $derived(directory.libraries.map(({ library }) => library.id));
const sourceOrder = $derived.by(() => {
  const ids = [...new Set([...libraryIds, ...initialRoute.sources, ...draft.route.sources])];
  if (reorderedSources) return [...new Set([...reorderedSources, ...ids])];
  const prioritized = new Set(initialRoute.sources);
  let position = 0;
  return ids.map((id) => (prioritized.has(id) ? initialRoute.sources[position++] : id));
});
const destinationOrder = $derived([
  ...new Set([...libraryIds, ...initialRoute.destinations, ...draft.route.destinations]),
]);
const routeReady = $derived(draft.route.sources.length > 0 && draft.route.destinations.length > 0);
const support = $derived(
  Object.fromEntries(
    channels.map(({ kind }) => [kind, channelSupport(kind, draft.route.sources, draft.route.destinations, profiles)]),
  ) as Record<Channel, ChannelSupport>,
);
const selectedIds = $derived([...draft.route.sources, ...draft.route.destinations]);
const checking = $derived(selectedIds.some((id) => profiles[id] === undefined));
const unavailable = $derived(selectedIds.some((id) => profiles[id] === "unavailable"));
const effective = $derived(
  chosen.filter(({ channel }) => ["available", "unknown"].includes(support[channel].availability)),
);
const memberships = $derived(draft.route.memberships ?? []);
const activeChannels = $derived(
  chosen.filter(({ channel }) => support[channel].availability === "available").map(({ channel }) => channel),
);
const destinations = $derived(
  draft.route.destinations.flatMap((id) => {
    const profile = profiles[id];
    if (!profile || profile === "unavailable") return [];
    const channels = [...activeChannels];
    if (memberships.some((route) => route.destination === id)) channels.push("membership");
    return [{ id, profile, channels }];
  }),
);
const writableFields = $derived(
  destinations.flatMap(({ profile }) =>
    profile.capabilityProfiles.flatMap(({ fields }) => fields.filter(({ writable }) => writable)),
  ),
);
const countable = $derived(writableFields.some(({ field }) => field.kind === "progress"));
const safeguards = $derived(channelSafeguards(activeChannels, writableFields));
const canCreate = $derived(
  destinations.some(
    ({ channels, profile }) =>
      channels.some((kind) => kind !== "notes") && profile.capabilityProfiles.some(({ creatable }) => creatable),
  ),
);
const warnings = $derived(
  destinations.flatMap(({ id, profile, channels }) => {
    const { fields, descriptions } = indirectEffects(channels, rules, profile);
    const name = libraryName(directory.byId.get(id));
    return fields.length ? [{ id, name, fields, descriptions }] : [];
  }),
);
const routeName = $derived.by(() => {
  const names = (ids: string[]) =>
    ids
      .flatMap((id) => directory.byId.get(id) ?? [])
      .map((entry) => libraryName(entry))
      .join(", ");
  if (!routeReady) return "";
  const sources = sourceOrder.filter((id) => draft.route.sources.includes(id));
  return `${names(sources)} \u2192 ${names(draft.route.destinations)}`.slice(0, 160);
});
const sourceMissing = $derived(attempted && !draft.route.sources.length);
const destinationMissing = $derived(attempted && !draft.route.destinations.length);
const channelsMissing = $derived(attempted && routeReady && !checking && !effective.length && !memberships.length);
const unchecked = $derived([
  ...new Set(
    directory.libraries
      .filter(({ connection: { checks }, library }) => {
        if (checks.timer || !draft.route.sources.includes(library.id)) return false;
        const profile = profiles[library.id];
        return !checks.follow || !profile || profile === "unavailable" || !profile.follow;
      })
      .map(({ connection }) => connection.displayName),
  ),
]);

const baseline = untrack(snapshot);
const dirty = $derived(snapshot() !== baseline);

$effect(() => {
  const ids = selectedIds;
  void revision;
  const signal = getAbortSignal();
  const missing = untrack(() => ids.filter((id) => profiles[id] === undefined));
  for (const id of missing) void loadProfile(id, signal);
});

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

async function loadProfile(id: string, signal: AbortSignal) {
  try {
    const result = await getProfile(id, { signal });
    if (!signal.aborted) profiles[id] = result;
  } catch {
    if (!signal.aborted) profiles[id] = "unavailable";
  }
}

function snapshot() {
  const sources = sourceOrder.filter((id) => draft.route.sources.includes(id));
  return JSON.stringify({ ...draft, route: { ...draft.route, sources, memberships, rules, channels: chosen } });
}

export function cancel() {
  if (busy) return;
  if (dirty) discard = oncancel;
  else oncancel();
}

function retry() {
  for (const id of selectedIds) if (profiles[id] === "unavailable") delete profiles[id];
  revision++;
}

function toggle(role: "sources" | "destinations", id: string) {
  const values = draft.route[role];
  const opposite = role === "sources" ? draft.route.destinations : draft.route.sources;
  if (opposite.includes(id)) return;
  if (values.includes(id)) {
    draft.route[role] = values.filter((value) => value !== id);
    draft.route.memberships = memberships.filter((route) => route.source !== id && route.destination !== id);
  } else draft.route[role] = [...values, id];
}

function select(channel: Channel) {
  if (support[channel].availability !== "available") return;
  chosen = chosen.some((value) => value.channel === channel)
    ? chosen.filter((value) => value.channel !== channel)
    : [...chosen, { channel, resolver: resolvers[channel][0] }];
}

function resolve(channel: Channel, resolver: Resolver) {
  const selected = chosen.find((value) => value.channel === channel);
  if (selected && resolvers[channel].includes(resolver)) selected.resolver = resolver;
}

async function focusInvalid() {
  await tick();
  form?.querySelector<HTMLElement>('[aria-invalid="true"], [data-invalid="true"]')?.focus();
}

async function save() {
  if (busy) return;
  attempted = true;
  error = "";
  if (sourceMissing || destinationMissing || channelsMissing) {
    await focusInvalid();
    return;
  }
  if (checking) return;
  const snapshot = $state.snapshot(draft);
  busy = true;
  try {
    const selectedSources = new Set(snapshot.route.sources);
    await onsave({
      ...snapshot,
      name: snapshot.name.trim() || routeName,
      route: {
        ...snapshot.route,
        sources: sourceOrder.filter((id) => selectedSources.has(id)),
        rules: $state.snapshot(rules),
        channels: $state.snapshot(effective),
      },
    });
  } catch (cause) {
    error = getErrorMessage(cause, "Couldn't save the policy.");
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
  <div class="page-gutter min-h-0 flex-1 space-y-(--section-gap) overflow-y-auto py-(--section-gap)">
    <section
      aria-labelledby={`${id}-route-heading`}
      class="min-w-0 space-y-3"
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
        sources={draft.route.sources}
        destinations={draft.route.destinations}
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
      data-invalid={channelsMissing}
      aria-describedby={channelsMissing ? `${id}-data-required` : undefined}
      tabindex="-1"
      class="min-w-0 space-y-3 rounded-control outline-offset-4 data-[invalid=true]:outline data-[invalid=true]:outline-danger/60"
    >
      <SectionHeading
        id={`${id}-data-heading`}
        icon={Layers}
      >
        Data
      </SectionHeading>
      {#if channelsMissing}
        <p
          class="text-meta text-danger"
          id={`${id}-data-required`}
        >
          Select at least one available data type.
        </p>
      {/if}
      {#if routeReady}
        <PolicyMemberships
          {directory}
          {profiles}
          sources={draft.route.sources}
          destinations={draft.route.destinations}
          review={draft.review}
          routes={memberships}
          onroutes={(routes) => (draft.route.memberships = routes)}
        />
        <PolicyChannels
          {chosen}
          {support}
          {countable}
          {safeguards}
          bind:rules
          counting={draft.route.progressCounting ?? policy.progressCounting}
          onselect={select}
          onresolve={resolve}
          oncount={(mode) => (draft.route.progressCounting = mode)}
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
                    <strong class="font-medium text-text-primary">{warning.name}</strong> &middot;
                    {warning.fields.join(", ")}
                  </p>
                  {#each warning.descriptions as description}
                    <p>{warning.name}. {description}</p>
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
      aria-labelledby={`${id}-run-heading`}
      class="min-w-0 space-y-3"
    >
      <SectionHeading
        id={`${id}-run-heading`}
        icon={CalendarClock}
      >
        When to run
      </SectionHeading>
      <PolicyRunOptions
        bind:enabled={draft.enabled}
        bind:review={draft.review}
        {unchecked}
      />
    </section>
    <Field
      label="Policy name"
      class="sm:max-w-md"
    >
      <TextInput
        bind:value={draft.name}
        maxlength={160}
        placeholder={routeName}
      />
    </Field>
    {#if unavailable}
      <Notice tone="warning">
        Trakkin couldn't check what some libraries support. Your selections haven't changed.
        {#snippet actions()}
          <Button
            size="sm"
            onclick={retry}
          >
            Retry
          </Button>
        {/snippet}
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
      {#if checking}
        Checking libraries&hellip;
      {:else if dirty}
        Unsaved changes
      {:else if !draft.enabled}
        On demand
      {:else if draft.review}
        Review required
      {:else}
        Automatic writes
      {/if}
    </span>
    <Button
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
      disabled={checking || (editing && !dirty)}
    >
      {editing ? "Save changes" : "Create policy"}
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
