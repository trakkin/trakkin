import assert from "node:assert/strict";
import { test } from "node:test";
import type { FilterStep } from "@trakkin/svelte";
import { filterEditor } from "@trakkin/svelte/filters";
import type { CatalogFilter, FilterOperator } from "#/lib/api/generated/client.ts";
import { parseValue } from "#/routes/catalog/filters.ts";

type Step = FilterStep<CatalogFilter>;

const { suggestions } = filterEditor<CatalogFilter>({ parseValue });

const between: FilterOperator = { name: "bt", label: "between", arity: "pair" };
const price: CatalogFilter = {
  name: "decimal:store.price",
  label: "Price",
  group: "metadata",
  valueType: "decimal",
  operators: [between, { name: "nl", label: "is missing", arity: "none" }],
  options: [],
};

function choose(step: Step, input: string) {
  const hints = suggestions([step.kind === "fields" ? price : step.field], step, input);
  assert.equal(hints.length, 1);
  return hints[0].choose();
}

test("both bounds of a decimal range are validated without floating-point conversion", () => {
  const first: Step = { kind: "value", field: price, operator: between };
  assert.throws(() => choose(first, "NaN"), /decimal/);
  const second = choose(first, "1.000000000000000001");
  assert.ok("kind" in second && second.kind === "value");
  assert.throws(() => choose(second, "not a number"), /decimal/);
  const condition = choose(second, "02.00");
  assert.ok("values" in condition);
  assert.deepEqual(condition.values, ["1.000000000000000001", "2"]);
});

test("calendar dates must exist and use the wire format", () => {
  const step: Step = {
    kind: "value",
    field: { ...price, valueType: "date" },
    operator: { name: "eq", label: "is", arity: "one" },
  };
  for (const date of ["2023-02-29", "2024-13-07", "01/02/2020"]) assert.throws(() => choose(step, date), /YYYY-MM-DD/);
  const condition = choose(step, "2024-02-29");
  assert.ok("values" in condition);
  assert.deepEqual(condition.values, ["2024-02-29"]);
});
