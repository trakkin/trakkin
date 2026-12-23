import assert from "node:assert/strict";
import { test } from "node:test";
import type { CatalogFilter, FilterOperator } from "#/lib/api/generated/client.ts";
import { editInput, filterLabel, suggestions, type Step } from "#/routes/catalog/filter-editor.ts";

const between: FilterOperator = { name: "range", label: "between", arity: "pair" };
const price: CatalogFilter = {
  name: "attribute",
  selector: "decimal:store.price",
  label: "Price",
  group: "metadata",
  valueType: "decimal",
  operators: [between, { name: "missing", label: "is missing", arity: "none" }],
  options: [],
};

function choose(step: Step, input: string) {
  const hints = suggestions([step.kind === "fields" ? price : step.field], step, input);
  assert.equal(hints.length, 1);
  return hints[0].choose();
}

test("a provider field can be found by label and filtered for absence without entering a value", () => {
  const operator = choose({ kind: "fields" }, "pri");
  assert.ok("kind" in operator && operator.kind === "operator");
  const condition = choose(operator, "missing");
  assert.ok("values" in condition);
  assert.deepEqual(condition.values, []);
  assert.equal(filterLabel(condition), "Price is missing");
});

test("both bounds of a decimal range are validated without floating-point conversion", () => {
  const first: Step = { kind: "value", field: price, operator: between };
  assert.throws(() => choose(first, "NaN"), /decimal/);
  const second = choose(first, "1.000000000000000001");
  assert.ok("kind" in second && second.kind === "value");
  assert.throws(() => choose(second, "not a number"), /decimal/);
  const condition = choose(second, "02.00");
  assert.ok("values" in condition);
  assert.deepEqual(condition.values, ["1.000000000000000001", "2"]);
  assert.equal(filterLabel(condition), "Price between 1.000000000000000001 and 2");
});

test("list values accept option labels but submit only the declared values", () => {
  const field: CatalogFilter = {
    ...price,
    valueType: "text",
    label: "Edition",
    options: [
      { label: "First edition", value: "v1" },
      { label: "Reprint", value: "v2" },
    ],
  };
  const step: Step = { kind: "value", field, operator: { name: "il", arity: "list", label: "is one of" } };
  const condition = choose(step, "first edition, v2");
  assert.ok("values" in condition);
  assert.deepEqual(condition.values, ["v1", "v2"]);
  assert.equal(filterLabel(condition), "Edition is one of First edition, Reprint");
  assert.throws(() => choose(step, "first edition, v3"), /Choose from/);
});

test("editing text lists preserves commas and backslashes without interpreting wildcard characters", () => {
  const field: CatalogFilter = { ...price, label: "Genres", selector: "text:genres", valueType: "text" };
  const step: Step = { kind: "value", field, operator: { name: "oneOf", label: "is one of", arity: "list" } };
  const condition = choose(step, String.raw`Drama, Comedy\, musical, C:\\, Science * Fiction?`);
  assert.ok("values" in condition);
  assert.deepEqual(condition.values, ["Drama", "Comedy, musical", "C:\\", "Science * Fiction?"]);
  assert.deepEqual(choose(step, editInput(condition)), condition);
  assert.throws(() => choose(step, "Drama, ,Comedy"), /Enter a value/);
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
