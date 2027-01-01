import { joined, sentenceLabel } from "@trakkin/svelte/format";
import {
  Status,
  type Field,
  type FieldProfile,
  type Item,
  type ItemValue,
  type Lock,
  type Profile,
  type ProgressCounter,
} from "#/lib/api/generated/client.ts";
import { normalizeDecimal, parseCalendarDate } from "#/lib/api/scalars.ts";
import { formatProgress, parseProgress } from "#/lib/presentation/progress.ts";
import { fieldKey } from "#/lib/presentation/synchronization.ts";

export type StateRow = {
  id: string;
  field: Field;
  value?: ItemValue | null;
  capability?: FieldProfile;
  counter?: ProgressCounter;
  lock?: Lock;
};

export function trackingSummary(item: Item) {
  const fields = item.state?.fields ?? [];
  const status = fields.find(({ field }) => field.kind === "status")?.value;
  const completed = fields.find(({ field }) => field.kind === "completed")?.value;
  const rating = fields.find(({ field }) => field.kind === "rating")?.value;
  const state =
    status?.kind === "status"
      ? status.value
      : completed?.kind === "flag" && completed.value
        ? Status.completed
        : undefined;
  const label = state ? sentenceLabel(state) : "";
  const progress = fields.flatMap(({ field, value }) => {
    if (field.kind !== "progress" || value?.kind !== "count") return [];
    const counter = item.addresses.find((address) => address.kind === "counter" && address.field === field.axis);
    const scale = counter?.kind === "counter" ? counter.ticksPerUnit : 1;
    const axis = counter?.kind === "counter" ? counter.axis : field.axis;
    const total = item.extents.find((extent) => extent.axis === field.axis && extent.complete)?.count;
    const current = formatProgress(value.value, scale);
    const text = total ? `${current} of ${formatProgress(total, scale)}` : current;
    return [{ text: `${sentenceLabel(axis)} ${text}`, ratio: total ? Math.min(1, value.value / total) : undefined }];
  });
  const score = rating?.kind === "rating" ? rating.value : "";
  return {
    label,
    completed: state === Status.completed,
    score,
    progress,
    description: joined(label, ...progress.map(({ text }) => text), score && `Rating ${score}`),
  };
}

export function stateRows(item: Item, profile: Profile | undefined, locks: Lock[]) {
  const rows = new Map<string, StateRow>();
  function row(field: Field): StateRow {
    const id = fieldKey(field);
    const existing = rows.get(id);
    if (existing) return existing;
    const created = { id, field };
    rows.set(id, created);
    return created;
  }

  for (const observation of item.state?.fields ?? []) row(observation.field).value = observation.value ?? null;
  const capabilities = profile?.capabilityProfiles.find(({ id }) => id === item.capabilityProfile);
  for (const capability of capabilities?.fields ?? []) row(capability.field).capability = capability;
  for (const lock of locks) row(lock.value.field).lock = lock;
  for (const address of item.addresses) {
    if (address.kind !== "counter" || address.ticksPerUnit <= 1) continue;
    const measured = rows.get(fieldKey({ kind: "progress", axis: address.field }));
    if (measured) measured.counter = address;
  }
  return [...rows.values()];
}

export function editText({ value, counter }: StateRow) {
  if (!value) return "";
  if (counter && value.kind === "count") return formatProgress(value.value, counter.ticksPerUnit);
  return value.kind === "instant" ? new Date(value.value).toISOString() : String(value.value);
}

export function editValue({ field, capability, counter }: StateRow, input: string): ItemValue | null {
  const text = field.kind === "note" ? input : input.trim();
  if (!text) {
    if (capability?.clearable) return null;
    throw new Error("Enter a value for this field.");
  }
  switch (field.kind) {
    case "tracking":
    case "named_flag":
    case "named_count":
      throw new Error("This provider field is read-only.");
    case "note":
      if (capability?.noteLimit && Array.from(text).length > capability.noteLimit)
        throw new Error(`Enter at most ${capability.noteLimit} characters.`);
      return { kind: "text", value: text };
    case "membership":
      if (text === "true" && capability?.writable) return { kind: "flag", value: true };
      if (text === "false" && capability?.list?.removable) return { kind: "flag", value: false };
      throw new Error("Choose an available membership change.");
    case "completed":
      if (text !== "true" && text !== "false") throw new Error("Choose a completion value.");
      return { kind: "flag", value: text === "true" };
    case "progress":
    case "completions": {
      if (counter) return { kind: "count", value: parseProgress(text, counter.ticksPerUnit) };
      const count = Number(text);
      if (!/^\d+$/.test(text) || count > 4_294_967_295) throw new Error("Enter a whole number of 0 or more.");
      return { kind: "count", value: count };
    }
    case "rating": {
      const value = normalizeDecimal(text);
      if (!value) throw new Error("Enter a decimal rating.");
      return { kind: "rating", value };
    }
    case "status": {
      const value = Object.values(Status).find((option) => option === text);
      if (!value) throw new Error("Choose a list status.");
      return { kind: "status", value };
    }
    case "started":
    case "finished": {
      if (parseCalendarDate(text)) return { kind: "date", value: text };
      const instant = Date.parse(text);
      if (!Number.isFinite(instant) || new Date(instant).toISOString() !== text) {
        throw new Error("Enter a date as YYYY-MM-DD or a UTC timestamp in ISO format.");
      }
      return { kind: "instant", value: instant };
    }
  }
}
