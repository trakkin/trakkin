import type { FieldValue, ItemResponse } from "$/lib/api/generated/client";

export function isCompleted(item: ItemResponse) {
  return item.fields.some(({ field, value }) => field.kind === "completed" && value.value === true);
}

export function describe({ field, value }: FieldValue) {
  if (field.kind === "completed") return value.value ? "completed" : "not completed";
  return `${field.axis} ${value.value}`;
}
