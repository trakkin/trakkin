import type {
  Field,
  FindingKind,
  ItemValue,
  ProgressCounter,
  ProposedWrite,
  RunStatus,
  RunTrigger,
} from "$/lib/api/generated/client";
import { countLabel, sentenceLabel } from "$/lib/presentation/format";
import { formatProgress } from "$/lib/presentation/progress";

export function runTone(status: RunStatus) {
  switch (status) {
    case "completed":
      return "success";
    case "failed":
      return "danger";
    case "awaiting_review":
      return "warning";
    case "previewed":
      return "accent";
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
  schedule: "Scheduled",
  source_change: "Library changed",
  mapping_update: "Mappings changed",
  policy_save: "Policy saved",
};
export const triggerLabel = (trigger: RunTrigger) => runTriggers[trigger];

export const findingLabels: Record<FindingKind, string> = {
  no_destination_match: "No destination match",
  progress_gap: "Progress gaps",
  conflict: "Conflicting observations",
  precedence_fallback: "Used source order instead of timestamps",
  unsupported_direction: "Unsupported direction",
  safeguard: "Blocked by safeguards",
  entry_creation_disabled: "Entry creation disabled",
  unsupported_field: "Unsupported changes",
  destination_unavailable: "Destination unavailable",
  lookup_failed: "Destination lookup failed",
  mapping_diagnostic: "Mapping issues",
  identifier_conflict: "Conflicting identifiers",
  planning_failed: "Planning failed",
};

export const isSimpleReference = (value: string) => /^[a-z\d][a-z\d._-]*:\/\/[\w./~%+-]+$/i.test(value);

export function fieldLabel(field: Field): string {
  if (field.kind === "progress") return `${sentenceLabel(field.axis)} progress`;
  return sentenceLabel(field.kind);
}

export function valueLabel(value?: ItemValue, counter?: ProgressCounter | null): string {
  if (!value) return "Unknown";
  if (value.kind === "flag") return value.value ? "Yes" : "No";
  if (counter)
    return `${formatProgress(value.value, counter.ticksPerUnit)} ${counter.axis} (${countLabel(value.value, "tick")})`;
  return String(value.value);
}

export function writeChanges(write: ProposedWrite) {
  const previous = new Map(write.before.map(({ field, value }) => [fieldKey(field), value]));
  const counters = new Map(write.progressCounters?.map((counter) => [counter.field, counter]));
  return write.fields.map(({ field, value }) => {
    const key = fieldKey(field);
    const counter = field.kind === "progress" ? counters.get(field.axis) : undefined;
    return {
      key,
      label: fieldLabel(field),
      before: valueLabel(previous.get(key), counter),
      after: valueLabel(value, counter),
    };
  });
}

export function fieldKey(field: Field): string {
  return field.kind === "progress" ? `${field.kind}:${field.axis}` : field.kind;
}
