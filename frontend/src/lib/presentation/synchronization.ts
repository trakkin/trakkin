import type { Field, ItemValue, ProposedWrite, RunStatus, RunTrigger } from "$/lib/api/generated/client";
import { sentenceLabel } from "$/lib/presentation/format";

export function runTone(status: RunStatus) {
  switch (status) {
    case "completed":
      return "success";
    case "failed":
      return "danger";
    case "awaiting_review":
      return "warning";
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
};
export const triggerLabel = (trigger: RunTrigger) => runTriggers[trigger];

export function fieldLabel(field: Field): string {
  if (field.kind === "progress") return `${sentenceLabel(field.axis)} progress`;
  return sentenceLabel(field.kind);
}

export function valueLabel(value?: ItemValue): string {
  if (!value) return "Unknown";
  if (value.kind === "flag") return value.value ? "Yes" : "No";
  return String(value.value);
}

export function writeChanges(write: ProposedWrite) {
  const previous = new Map(write.before.map(({ field, value }) => [fieldKey(field), value]));
  return write.fields.map(({ field, value }) => {
    const key = fieldKey(field);
    return {
      key,
      label: fieldLabel(field),
      before: valueLabel(previous.get(key)),
      after: valueLabel(value),
    };
  });
}

export function fieldKey(field: Field): string {
  return field.kind === "progress" ? `${field.kind}:${field.axis}` : field.kind;
}
