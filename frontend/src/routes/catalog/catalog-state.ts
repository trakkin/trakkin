import type { Field, Item, ItemValue, ProgressCounter } from "$/lib/api/generated/client";
import { fieldKey } from "$/lib/presentation/synchronization";

type StateRow = {
  id: string;
  field: Field;
  value: ItemValue;
  counter?: ProgressCounter;
};

export function stateRows(item: Item): StateRow[] {
  const rows = new Map<string, StateRow>();
  for (const { field, value } of item.state?.fields ?? []) {
    const id = fieldKey(field);
    rows.set(id, { id, field, value });
  }
  for (const address of item.addresses) {
    if (address.kind !== "counter" || address.ticksPerUnit <= 1) continue;
    const measured = rows.get(fieldKey({ kind: "progress", axis: address.field }));
    if (measured) measured.counter = address;
  }
  return [...rows.values()];
}
