import assert from "node:assert/strict";
import { test } from "node:test";
import { normalizeDecimal } from "#/lib/api/scalars.ts";

test("decimal input normalizes without rounding", () => {
  assert.equal(normalizeDecimal(" +0007.0000000000000001 "), "7.0000000000000001");
  assert.equal(normalizeDecimal("-.500"), "-0.5");
  assert.equal(normalizeDecimal("-0.00"), "0");
  assert.equal(normalizeDecimal("79228162514264337593543950335"), "79228162514264337593543950335");
  for (const invalid of ["", ".", "1e-3", "1,5", "79228162514264337593543950336", "0." + "0".repeat(28) + "1"]) {
    assert.equal(normalizeDecimal(invalid), undefined, invalid);
  }
});
