import assert from "node:assert/strict";
import { test } from "node:test";
import { valueLabel } from "$/lib/presentation/synchronization";
import { stateRows } from "$/routes/catalog/catalog-state";
import { catalogEntry } from "$tests/support/catalog";

test("scaled progress shows exact values in units and ticks", () => {
  const { item } = catalogEntry("Northstar", "library/one");
  for (const [scale, ticks, text] of [
    [1000, 1250, "1.25"],
    [3, 2, "2/3"],
    [6, 9, "1.5"],
    [100, 0, "0"],
    [4294967295, 1, "1/4294967295"],
  ] as const) {
    item.addresses = [
      { kind: "counter", reference: "local://1", field: "position", axis: "unit", ticksPerUnit: scale },
    ];
    item.state = {
      tracked: true,
      fields: [{ field: { kind: "progress", axis: "position" }, value: { kind: "count", value: ticks } }],
    };
    const [row] = stateRows(item);
    assert.equal(
      valueLabel(row.value, row.counter),
      `${text} unit (${ticks.toLocaleString()} ${ticks === 1 ? "tick" : "ticks"})`,
    );
  }
});
