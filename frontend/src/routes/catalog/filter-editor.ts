import type { FilterHint, FilterStep } from "@trakkin/svelte";
import type { CatalogFilter, FilterGroup, FilterType } from "#/lib/api/generated/client.ts";
import { normalizeDecimal, parseCalendarDate, parseHexBytes, parseSigned64 } from "#/lib/api/scalars.ts";
import { sentenceLabel } from "#/lib/presentation/format.ts";
import type { Filter } from "#/routes/catalog/filters.ts";

export type Step = FilterStep<CatalogFilter>;
type ValueStep = Extract<Step, { kind: "value" }>;
type Hint = FilterHint<CatalogFilter>;

export function placeholder(step: Step): string {
  if (step.kind === "fields") return "Find a field\u2026";
  if (step.kind === "operator") return "Choose an operator\u2026";
  if (step.operator.arity === "list") return "Comma-separated values";
  if (step.operator.arity === "pair") return step.lower ? "Upper bound" : "Lower bound";
  switch (step.field.valueType) {
    case "integer":
      return "Whole number";
    case "decimal":
      return "Number";
    case "timestamp":
      return "Unix milliseconds";
    case "date":
      return "YYYY-MM-DD";
    case "bytes":
      return "Hexadecimal bytes";
    default:
      return "Value";
  }
}

export function filterLabel({ field, operator, values }: Filter) {
  const label = `${field.label} ${operator.label}`;
  const names = values.map((value) => field.options.find((option) => option.value === value)?.label ?? value);
  if (!names.length) return label;
  if (operator.arity === "list")
    return `${label} ${names.map((name) => (name.includes(",") ? `"${name}"` : name)).join(", ")}`;
  return `${label} ${names.join(" and ")}`;
}

function parseValue(type: FilterType, input: string): string {
  const value = input.trim();
  switch (type) {
    case "integer":
    case "timestamp":
      if (!parseSigned64(value)) throw new Error("Enter a whole number.");
      return value;
    case "decimal": {
      const decimal = normalizeDecimal(value);
      if (!decimal) throw new Error("Enter a decimal number.");
      return decimal;
    }
    case "bytes": {
      const hex = parseHexBytes(value);
      if (!hex) throw new Error("Enter hexadecimal bytes.");
      return hex;
    }
    case "date": {
      if (!parseCalendarDate(value)) throw new Error("Enter a date as YYYY-MM-DD.");
      return value;
    }
    default:
      if (!value) throw new Error("Enter a value.");
      return input;
  }
}

export function editInput({ field, operator, values }: Filter): string {
  if (operator.arity === "list") return values.map((value) => value.replace(/[\\,]/g, "\\$&")).join(", ");
  return field.options.length ? "" : (values[0] ?? "");
}

function listValues(field: CatalogFilter, input: string) {
  const parts = [""];
  for (let i = 0; i < input.length; i++) {
    const char = input[i];
    if (char === ",") parts.push("");
    else if (char === "\\" && (input[i + 1] === "," || input[i + 1] === "\\")) parts[parts.length - 1] += input[++i];
    else parts[parts.length - 1] += char;
  }
  return parts.map((part) => {
    const value = parseValue(field.valueType, part.trim());
    if (!field.options.length) return value;
    const choice = field.options.find(
      ({ label, value: key }) => key === value || label.toLowerCase() === value.toLowerCase(),
    );
    if (!choice) throw new Error(`Choose from ${field.options.map(({ label }) => label).join(", ")}.`);
    return choice.value;
  });
}

function valueHints(step: ValueStep, input: string): Hint[] {
  const { field, operator, lower } = step;
  if (field.options.length && operator.arity === "one") {
    return field.options.map(({ label, value }) => ({ label, choose: () => ({ field, operator, values: [value] }) }));
  }
  if (!input.trim()) return [];
  const needsUpper = operator.arity === "pair" && !lower;
  return [
    {
      label: `${field.label} ${operator.label} ${lower ? lower + " and " : ""}${input}`,
      detail: needsUpper ? "Next" : "Apply",
      choose: () => {
        if (operator.arity === "list") return { field, operator, values: listValues(field, input) };
        const value = parseValue(field.valueType, input);
        if (needsUpper) return { ...step, lower: value };
        return { field, operator, values: lower ? [lower, value] : [value] };
      },
    },
  ];
}

function groupHints(fields: CatalogFilter[]): Hint[] {
  const groups = new Map<FilterGroup, string[]>();
  for (const { group, label } of fields) {
    const labels = groups.get(group);
    if (labels) labels.push(label);
    else groups.set(group, [label]);
  }
  return Array.from(groups, ([group, labels]) => ({
    group,
    label: sentenceLabel(group),
    detail: labels.slice(0, 2).join(", "),
    count: labels.length,
    choose: () => ({ kind: "fields", group }),
  }));
}

export function suggestions(fields: CatalogFilter[], step: Step | undefined, input: string): Hint[] {
  const needle = input.trim().toLowerCase();
  const matches = (label: string) => label.toLowerCase().includes(needle);
  if (step?.kind === "value") return valueHints(step, input).filter(({ label }) => matches(label));
  if (step?.kind === "operator") {
    const { field } = step;
    return field.operators
      .filter(({ label }) => matches(label))
      .map((operator) => ({
        label: operator.label,
        detail: operator.hint ?? undefined,
        choose: () =>
          operator.arity === "none" ? { field, operator, values: [] } : { kind: "value", field, operator },
      }));
  }
  if (!step?.group && !needle) return groupHints(fields);
  return fields
    .filter((field) => (!step?.group || field.group === step.group) && matches(field.label))
    .map((field) => ({
      group: field.group,
      label: field.label,
      detail: step?.group ? sentenceLabel(field.valueType) : sentenceLabel(field.group),
      choose: () => ({ kind: "operator", field }),
    }));
}
