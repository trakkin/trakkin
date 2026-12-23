import assert from "node:assert/strict";
import { test } from "node:test";
import type { Lock, Profile } from "#/lib/api/generated/client.ts";
import { valueLabel } from "#/lib/presentation/synchronization.ts";
import { editText, editValue, stateRows, type StateRow } from "#/routes/catalog/catalog-state.ts";
import { catalogEntry } from "#tests/support/catalog.ts";

test("state rows join observed values, capabilities and locks by field and axis", () => {
  const { item } = catalogEntry("Northstar", "library/one");
  const chapters = { kind: "progress", axis: "chapter" } as const;
  const volumes = { kind: "progress", axis: "volume" } as const;
  item.state = { tracked: true, fields: [{ field: chapters, value: null }] };
  const profile: Profile = {
    capabilityProfiles: [
      {
        id: "different",
        fields: [{ field: chapters, writable: true, clearable: true }],
        removable: false,
        creatable: false,
        appendHistory: false,
      },
      {
        id: item.capabilityProfile,
        fields: [{ field: volumes, writable: true, clearable: false }],
        removable: false,
        creatable: false,
        appendHistory: false,
      },
    ],
    maximumWrites: 1,
    listEvents: false,
    writeEvents: false,
    lookupNamespaces: [],
    watch: false,
    callbacks: false,
  };
  const lock: Lock = { mode: "permanent", itemKey: item.key, value: { field: volumes, value: null } };
  const rows = stateRows(item, profile, [lock]);
  assert.equal(rows.length, 2);
  assert.equal(rows[0].value, null);
  assert.equal(rows[0].capability, undefined);
  assert.equal(rows[1].value, undefined);
  assert.equal(rows[1].capability?.writable, true);
  assert.equal(rows[1].lock, lock);
  assert.throws(() => editValue(rows[1], ""), /Enter a value/);
  assert.throws(() => editValue(rows[1], "1e2"), /count/);
  assert.deepEqual(editValue(rows[1], "0"), { kind: "count", value: 0 });
});

test("scaled progress preserves exact values and rejects unrepresentable edits", () => {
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
    const [row] = stateRows(item, undefined, []);
    assert.equal(editText(row), text);
    assert.equal(
      valueLabel(row.value, row.counter),
      `${text} unit (${ticks.toLocaleString()} ${ticks === 1 ? "tick" : "ticks"})`,
    );
    assert.deepEqual(editValue(row, text), row.value);
    for (const invalid of ["1/0", "-1", "1e3", "0.00000000001", "4294967296"])
      assert.throws(() => editValue(row, invalid));
  }
});

test("editing a timestamp keeps its precision unless a calendar date is chosen", () => {
  const row: StateRow = { id: "started", field: { kind: "started" }, value: { kind: "instant", value: 1710922056789 } };
  assert.deepEqual(editValue(row, editText(row)), row.value);
  assert.deepEqual(editValue(row, "2024-03-20"), { kind: "date", value: "2024-03-20" });
  assert.throws(() => editValue(row, "2024-02-30"), /date/);
});

test("notes preserve whitespace, enforce Unicode limits and clear explicitly", () => {
  const field = { kind: "note" } as const;
  const row: StateRow = { id: "note", field, capability: { field, writable: true, clearable: true, noteLimit: 4 } };
  const text = " 📖\n ";
  assert.deepEqual(editValue(row, text), { kind: "text", value: text });
  assert.throws(() => editValue(row, text + "!"), /at most 4/);
  assert.equal(editValue(row, ""), null);
});

test("add-only lists cannot be cleared or removed", () => {
  const field = { kind: "membership", list: "tracked" } as const;
  const row: StateRow = {
    id: "tracked",
    field,
    capability: {
      field,
      writable: true,
      clearable: false,
      list: { label: "Tracked", removable: false, autoConsumed: false },
    },
  };
  assert.deepEqual(editValue(row, "true"), { kind: "flag", value: true });
  assert.throws(() => editValue(row, "false"), /available membership/);
  assert.throws(() => editValue(row, ""), /Enter a value/);
});
