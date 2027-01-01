import { joined } from "@trakkin/svelte/format";
import type {
  Channel,
  Field,
  FieldProfile,
  ListProfile,
  Profile,
  Resolver,
  Rules,
} from "#/lib/api/generated/client.ts";
import { policy } from "#/lib/api/generated/policy.ts";

export type Safeguard = { rule: keyof Rules; label: string; inverted?: boolean; description?: string };

export type ChannelSafeguards = Partial<Record<Channel, Safeguard[]>>;

export type ProfileResults = Record<string, Profile | "unavailable" | undefined>;

export type Support = { total: number; capable: number; loading: number; unavailable: number };

export type ChannelSupport = {
  sources: Support;
  destinations: Support;
  availability: "no_route" | "available" | "unsupported" | "loading" | "unknown";
  reason?: string;
};

export const channels: { kind: Channel; title: string; description?: string }[] = [
  {
    kind: "progress",
    title: "Progress",
    description: "Sync completed items or a total count, depending on what the destination tracks.",
  },
  { kind: "rating", title: "Ratings", description: "Trakkin converts ratings to the destination's scale." },
  { kind: "status", title: "List status" },
  { kind: "dates", title: "Start and finish dates" },
  { kind: "completions", title: "Times completed" },
  { kind: "membership", title: "List membership" },
  {
    kind: "notes",
    title: "Notes",
    description: "Copy plain text to private entries. Replacing or clearing a note requires review.",
  },
  { kind: "history", title: "History", description: "Add completed plays with their original dates." },
];

export const resolvers: Record<Channel, readonly Resolver[]> = policy.resolvers;

export const strategies: Record<Resolver, { label: string; description?: string }> = {
  union: {
    label: "Combine progress",
    description: "Count each completed item once. If sources report totals for the same unit, use the highest total.",
  },
  precedence: {
    label: "Follow source order",
    description: "Use the first source that reports this field. Zero and an explicit blank both count.",
  },
  latest: {
    label: "Use the latest change",
    description: "Use the most recent change reported by a source. If times are missing or tied, use source order.",
  },
  maximum: { label: "Use the highest value" },
  unanimous: { label: "Require agreement", description: "Only sync a value if all sources that report it agree." },
  merge: { label: "Merge events" },
};

export function channelSafeguards(
  selected: readonly Channel[],
  writableFields: readonly FieldProfile[],
): ChannelSafeguards {
  const result: ChannelSafeguards = {};
  function add(card: Channel, safeguard: Safeguard) {
    (result[card] ??= []).push(safeguard);
  }
  const writes = (kind: Field["kind"]) => writableFields.some(({ field }) => field.kind === kind);
  const progress = selected.includes("progress");
  const completions = selected.includes("completions");
  const derivedStatus = progress && writes("status");
  if (completions) {
    add("completions", {
      rule: "decreaseCompletions",
      label: "Keep higher completion counts",
      inverted: true,
    });
  }
  if (progress && writes("completed"))
    add("progress", { rule: "removeCompletion", label: "Keep completed items complete", inverted: true });
  if (derivedStatus) add("progress", { rule: "deriveStatus", label: "Fill in status from progress" });
  if (selected.includes("status") || derivedStatus) {
    add(selected.includes("status") ? "status" : "progress", {
      rule: "regressStatus",
      label: "Keep titles marked Completed",
      inverted: true,
    });
  }
  if (progress && selected.includes("status") && writes("status") && writes("progress")) {
    add("status", {
      rule: "startRepeats",
      label: "Review starting a repeat",
      description:
        "Allow a new pass to reset progress and change Completed to Repeating when both sources confirm the same number of completions. Each reset needs approval.",
    });
  }
  if (selected.includes("rating")) add("rating", { rule: "overwriteRatings", label: "Replace existing ratings" });

  const clearable = (["rating", "status", "dates", "notes"] as const).filter(
    (card) =>
      selected.includes(card) &&
      writableFields.some(
        ({ field, clearable }) =>
          clearable && policy.routes.some((route) => route.channel === card && route.write === field.kind),
      ),
  );
  const [first, ...others] = clearable;
  if (first) {
    const labels = { rating: "ratings", status: "list status", dates: "dates", notes: "notes" };
    add(first, {
      rule: "clearValues",
      label: "Keep existing values when the source reports a blank",
      inverted: true,
      description: others.length ? `Also applies to ${others.map((card) => labels[card]).join(" and ")}.` : undefined,
    });
  }
  return result;
}

export function supportsField(profile: Profile, role: "read" | "write", test: (field: Field) => boolean) {
  return profile.capabilityProfiles.some((capabilities) =>
    capabilities.fields.some(({ field, writable }) => test(field) && (role === "read" || writable)),
  );
}

export function summarize(ids: string[], profiles: ProfileResults, capable: (profile: Profile) => boolean): Support {
  const result: Support = { total: ids.length, capable: 0, loading: 0, unavailable: 0 };
  for (const id of ids) {
    const profile = profiles[id];
    if (profile === undefined) result.loading++;
    else if (profile === "unavailable") result.unavailable++;
    else if (capable(profile)) result.capable++;
  }
  return result;
}

export function channelSupport(
  channel: Channel,
  sourceIds: string[],
  destinationIds: string[],
  profiles: ProfileResults,
): ChannelSupport {
  function read(profile: Profile, field?: Field["kind"]) {
    if (channel === "history") return profile.listEvents;
    return supportsField(profile, "read", (value) =>
      field ? value.kind === field : routes.some((route) => route.read === value.kind),
    );
  }
  function write(profile: Profile, field?: Field["kind"]) {
    if (profile.maximumWrites <= 0) return false;
    if (channel === "history")
      return profile.writeEvents && profile.capabilityProfiles.some((capabilities) => capabilities.appendHistory);
    return supportsField(profile, "write", (value) =>
      field ? value.kind === field : routes.some((route) => route.write === value.kind),
    );
  }
  const routes = policy.routes.filter((route) => route.channel === channel);
  let sources = summarize(sourceIds, profiles, read);
  let destinations = summarize(destinationIds, profiles, write);
  const format = (availability: ChannelSupport["availability"], reason?: string) => ({
    sources,
    destinations,
    availability,
    reason,
  });
  if (!sources.total || !destinations.total) return format("no_route");

  const missingSources = sources.loading + sources.unavailable;
  const missingTargets = destinations.loading + destinations.unavailable;
  const noRead = !sources.capable && !missingSources;
  const noWrite = !destinations.capable && !missingTargets;
  if (noRead && noWrite)
    return format("unsupported", "No source can send this data and no destination can receive it.");
  if (noRead) return format("unsupported", "No selected source can provide this data.");
  if (noWrite) return format("unsupported", "No selected destination can accept this data.");
  if (destinations.total > destinations.capable + missingTargets)
    return format("unsupported", "Not every destination can accept this data.");
  if (channel !== "history") {
    const possible = routes.filter(
      ({ read: input, write: output }) =>
        summarize(sourceIds, profiles, (source) => read(source, input)).capable &&
        summarize(destinationIds, profiles, (target) => write(target, output)).capable,
    );
    sources = summarize(sourceIds, profiles, (source) => possible.some((route) => read(source, route.read)));
    destinations = summarize(destinationIds, profiles, (target) =>
      possible.some((route) => write(target, route.write)),
    );
    if (!missingSources && destinations.total > destinations.capable + missingTargets)
      return format(
        "unsupported",
        channel === "progress"
          ? "A total count doesn't say which items you completed."
          : "Source and destination fields don't match.",
      );
  }
  if (sources.loading || destinations.loading) return format("loading");
  if (sources.unavailable || destinations.unavailable)
    return format("unknown", "Trakkin couldn't check support for this data.");
  function firstWatchOnly(id: string) {
    const profile = profiles[id];
    return profile && profile !== "unavailable" && profile.firstWatchOnly;
  }
  if (channel === "progress" && destinationIds.some(firstWatchOnly))
    return format("available", "Keep the original dates when the source provides them.");
  if (channel === "history" && [...sourceIds, ...destinationIds].some(firstWatchOnly))
    return format("available", "Sync the first time you finished each item, with its original date. Skip repeats.");
  return format("available");
}

export function indirectEffects(selected: Channel[], rules: Rules, profile: Profile) {
  const operations = new Set(selected);
  for (const channel of selected) {
    if (rules.createEntries && profile.capabilityProfiles.some((capabilities) => capabilities.creatable)) {
      for (const operation of policy.onCreate[channel]) operations.add(operation);
    }
    if (rules.deriveStatus && supportsField(profile, "write", (field) => field.kind === "status")) {
      for (const operation of policy.onDerive[channel]) operations.add(operation);
    }
  }
  const affected = new Set(operations);
  const descriptions = new Set<string>();
  for (const operation of operations) {
    const effect = profile.writeEffects?.[operation];
    if (!effect) continue;
    for (const field of effect.affects) affected.add(field);
    const description = effect.description.trim();
    if (description && effect.affects.some((field) => !selected.includes(field))) descriptions.add(description);
  }
  const fields = channels
    .filter(({ kind }) => !selected.includes(kind) && affected.has(kind))
    .map(({ title }) => title);
  return { fields, descriptions: [...descriptions] };
}

export function listOptions(
  ids: string[],
  profiles: ProfileResults,
  names: Map<string, string>,
  role: "read" | "write",
) {
  return ids.flatMap((id) => {
    const profile = profiles[id];
    if (!profile || profile === "unavailable" || (role === "write" && !profile.maximumWrites)) return [];
    const lists = new Map<string, ListProfile>();
    for (const { fields } of profile.capabilityProfiles) {
      for (const { field, list, writable } of fields) {
        if (field.kind !== "membership" || !list || (role === "write" && !writable)) continue;
        const existing = lists.get(field.list);
        if (existing) {
          existing.removable &&= list.removable;
          existing.autoConsumed ||= list.autoConsumed;
        } else {
          lists.set(field.list, { ...list });
        }
      }
    }
    return Array.from(lists, ([key, list]) => {
      const semantic = list.semantic === list.label.toLowerCase() ? undefined : list.semantic;
      const label = joined(names.get(id) ?? id, list.label, semantic);
      return { ...list, id, key, value: JSON.stringify([id, key]), label };
    });
  });
}
