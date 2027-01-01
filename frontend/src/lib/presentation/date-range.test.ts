import assert from "node:assert/strict";
import { test } from "node:test";
import { parseDate } from "@internationalized/date";
import { dateBounds } from "#/lib/presentation/date-range.ts";

test("an inclusive calendar range ends at the next local midnight across daylight saving changes", () => {
  const zone = "America/New_York";
  const day = parseDate("2026-03-08");
  assert.deepEqual(dateBounds({ start: day, end: day }, zone), {
    from: Date.parse("2026-03-08T05:00:00Z"),
    until: Date.parse("2026-03-09T04:00:00Z"),
  });
  assert.deepEqual(dateBounds({ start: parseDate("2026-10-31"), end: parseDate("2026-11-01") }, zone), {
    from: Date.parse("2026-10-31T04:00:00Z"),
    until: Date.parse("2026-11-02T05:00:00Z"),
  });
});
