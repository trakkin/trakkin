import assert from "node:assert/strict";
import { test } from "node:test";
import { parseValue } from "#/routes/catalog/filters.ts";

test("decimal filters preserve precision and reject non-numbers", () => {
  assert.equal(parseValue("decimal", "01.000000000000000001"), "1.000000000000000001");
  assert.throws(() => parseValue("decimal", "NaN"));
});

test("calendar dates must exist and use the wire format", () => {
  for (const date of ["2023-02-29", "2024-13-07", "01/02/2020"]) assert.throws(() => parseValue("date", date));
  assert.equal(parseValue("date", "2024-02-29"), "2024-02-29");
});
