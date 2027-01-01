import { countLabel, sentenceLabel } from "@trakkin/svelte/format";
import type {
  Coordinate,
  Field,
  FindingKind,
  ItemValue,
  ObservedField,
  ProgressCounter,
  ProposedWrite,
  Protection,
  RunStatus,
  RunTrigger,
} from "#/lib/api/generated/client.ts";
import { formatInstant } from "#/lib/presentation/format.ts";
import { formatProgress } from "#/lib/presentation/progress.ts";

export function isPreparing(status: RunStatus) {
  return status === "queued" || status === "planning";
}

export function isActive(status: RunStatus) {
  return isPreparing(status) || status === "applying";
}

export function isReviewable(status: RunStatus) {
  return status === "awaiting_review" || status === "previewed";
}

export function runTone(status: RunStatus) {
  switch (status) {
    case "completed":
      return "success";
    case "failed":
      return "danger";
    case "queued":
    case "planning":
    case "applying":
      return "info";
    default:
      return "neutral";
  }
}

const runTriggers: Record<RunTrigger, string> = {
  manual: "Manual",
  source_change: "Library changed",
  mapping_update: "Mappings changed",
  policy_save: "Policy saved",
  edit: "Catalog edit",
  recovery: "Recovery",
};

export const triggerLabel = (trigger: RunTrigger) => runTriggers[trigger];

export const lockOptions: { value: Protection; label: string }[] = [
  { value: "until_sources_change", label: "Lock until sources change" },
  { value: "permanent", label: "Lock permanently" },
  { value: "none", label: "Don't lock" },
];

export const findingLabels: Record<FindingKind, string> = {
  no_destination_match: "No destination match",
  progress_gap: "Progress gaps",
  conflict: "Conflicting observations",
  precedence_fallback: "Used source order instead of timestamps",
  unsupported_direction: "Unsupported direction",
  safeguard: "Blocked by safeguards",
  entry_creation_disabled: "Not in the destination library",
  unsupported_field: "Unsupported changes",
  destination_unavailable: "Destination unavailable",
  lookup_failed: "Destination lookup failed",
  mapping_diagnostic: "Mapping issues",
  identifier_conflict: "Conflicting identifiers",
  history_unsupported: "History not supported",
  locked: "Locked fields",
  planning_failed: "Planning failed",
};

export const isSimpleReference = (value: string) => /^[a-z\d][a-z\d._-]*:\/\/[\w./~%+-]+$/i.test(value);

export function fieldLabel(field: Field): string {
  if (field.kind === "tracking") return "Library entry";
  if (field.kind === "membership") return `List \u00b7 ${field.list}`;
  if ("reference" in field) return field.reference;
  if (field.kind === "progress") return `${sentenceLabel(field.axis)} progress`;
  return sentenceLabel(field.kind);
}

export function positionLabel(position: Coordinate[]) {
  return position.map(({ axis, value }) => `${sentenceLabel(axis)} ${value}`).join(", ");
}

export function valueLabel(value?: ItemValue | null, counter?: ProgressCounter | null): string {
  if (value === undefined) return "Unknown";
  if (value === null) return "Empty";
  if (counter && value.kind === "count")
    return `${formatProgress(value.value, counter.ticksPerUnit)} ${counter.axis} (${countLabel(value.value, "tick")})`;
  if (value.kind === "flag") return value.value ? "Yes" : "No";
  if (value.kind === "status") return sentenceLabel(value.value);
  if (value.kind === "instant") return formatInstant(value.value);
  return String(value.value);
}

export function changeLabels({ before, after, beforeCounter, afterCounter }: ObservedField) {
  return {
    key: fieldKey(after.field),
    label: fieldLabel(after.field),
    cleared: after.value == null,
    before: valueLabel(before ? (before.value ?? null) : undefined, beforeCounter),
    after: valueLabel(after.value ?? null, afterCounter),
  };
}

export function writeChanges(write: ProposedWrite) {
  const previous = new Map(write.before.map((field) => [fieldKey(field.field), field]));
  const counters = new Map(write.progressCounters?.map((counter) => [counter.field, counter]));
  return write.fields.map((after) => {
    const before = previous.get(fieldKey(after.field));
    const counter = after.field.kind === "progress" ? counters.get(after.field.axis) : undefined;
    const change = changeLabels({ before, after, beforeCounter: counter, afterCounter: counter });
    if (!before && write.operation === "create") return { ...change, before: undefined };
    if (before && !before.value && after.field.kind === "note")
      return { ...change, label: "New note", before: undefined };
    return change;
  });
}

export function fieldKey(field: Field): string {
  if (field.kind === "membership") return `membership:${field.list}`;
  if ("reference" in field) return `${field.kind}:${field.reference}`;
  return field.kind === "progress" ? `${field.kind}:${field.axis}` : field.kind;
}
