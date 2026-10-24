import type { Field, FieldProfile, Profile, Resolver, Rules, Selection } from "$/lib/api/generated/client";
import { policy } from "$/lib/api/generated/policy";

export type Safeguard = { rule: keyof Rules; label: string };

export type DataSafeguards = Partial<Record<Selection, Safeguard[]>>;

export type ProfileResults = Record<string, Profile | "unavailable" | undefined>;

export type Support = { total: number; capable: number; loading: number; unavailable: number };

export type DataSupport = {
  sources: Support;
  destinations: Support;
  availability: "no_route" | "available" | "unsupported" | "loading" | "unknown";
  reason?: string;
};

export const selections = [
  {
    kind: "progress",
    title: "Progress",
    description: "Sync completed items or a total count, depending on what the destination tracks.",
  },
] satisfies { kind: Selection; title: string; description?: string }[];

export const resolvers: Record<Selection, readonly Resolver[]> = policy.resolvers;

export const strategies: Record<Resolver, { label: string; description?: string }> = {
  union: {
    label: "Combine progress",
    description: "Count each completed item once. If sources report totals for the same unit, use the highest total.",
  },
  precedence: {
    label: "Follow source order",
    description: "Use the first source that reports this field. A count of zero counts.",
  },
  latest: {
    label: "Use the latest change",
    description: "Use the most recent change reported by a source. If times are missing or tied, use source order.",
  },
  maximum: { label: "Use the highest value" },
  unanimous: { label: "Require agreement", description: "Only sync a value if all sources that report it agree." },
};

export function dataSafeguards(data: readonly Selection[], writableFields: readonly FieldProfile[]): DataSafeguards {
  const result: DataSafeguards = {};
  if (data.includes("progress") && writableFields.some(({ field }) => field.kind === "completed"))
    result.progress = [{ rule: "removeCompletion", label: "Keep completed items complete" }];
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

export function dataSupport(
  data: Selection,
  sourceIds: string[],
  destinationIds: string[],
  profiles: ProfileResults,
): DataSupport {
  function read(profile: Profile, field?: Field["kind"]) {
    return supportsField(profile, "read", (value) =>
      field ? value.kind === field : routes.some((route) => route.read === value.kind),
    );
  }
  function write(profile: Profile, field?: Field["kind"]) {
    if (profile.maximumWrites <= 0) return false;
    return supportsField(profile, "write", (value) =>
      field ? value.kind === field : routes.some((route) => route.write === value.kind),
    );
  }
  const routes = policy.routes.filter((route) => route.data === data);
  let sources = summarize(sourceIds, profiles, read);
  let destinations = summarize(destinationIds, profiles, write);
  const format = (availability: DataSupport["availability"], reason?: string) => ({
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
  const possible = routes.filter(
    ({ read: input, write: output }) =>
      summarize(sourceIds, profiles, (source) => read(source, input)).capable &&
      summarize(destinationIds, profiles, (target) => write(target, output)).capable,
  );
  sources = summarize(sourceIds, profiles, (source) => possible.some((route) => read(source, route.read)));
  destinations = summarize(destinationIds, profiles, (target) => possible.some((route) => write(target, route.write)));
  if (!missingSources && destinations.total > destinations.capable + missingTargets)
    return format("unsupported", "A total count doesn't say which items you completed.");
  if (sources.loading || destinations.loading) return format("loading");
  if (sources.unavailable || destinations.unavailable)
    return format("unknown", "Trakkin couldn't check support for this data.");
  return format("available");
}
