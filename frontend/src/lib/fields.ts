import type { Item } from "$/lib/api/generated/client";

export function isCompleted(item: Item) {
  return !!item.state?.fields.some(({ field, value }) => field.kind === "completed" && value.value === true);
}
