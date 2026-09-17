import type { FieldValue, Item } from "$/lib/api/generated/client";

export function isCompleted(item: Item) {
  return !!item.state?.fields.some(({ field, value }) => field.kind === "completed" && value.value === true);
}

export function describe({ field, value }: FieldValue) {
  if (field.kind === "completed") return value.value ? "completed" : "not completed";
  return `${field.axis} ${value.value}`;
}
