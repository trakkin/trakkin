import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { cronFieldCountError, cronParts, cronPreview, updateCronPart } from "#/lib/presentation/cron.ts";

test("the next run matches the examples the server is tested with", () => {
  const vectors: [string, string, string | null][] = JSON.parse(
    readFileSync(new URL("../../../../backend/tests/fixtures/cron.json", import.meta.url), "utf8"),
  );
  for (const [expression, start, end] of vectors) {
    const actual = cronPreview(expression, new Date(start));
    assert.equal(actual?.next?.toISOString(), end ? new Date(end).toISOString() : undefined, expression);
  }
});

test("changing a picker field preserves the other cron tokens", () => {
  const parts = cronParts("  */15  6-18  *  JAN  MON#2 ");
  assert.ok(parts);
  assert.equal(updateCronPart(parts, 1, "7"), "*/15 7 * JAN MON#2");
});

test("a timer can be blank but not incomplete", () => {
  assert.equal(cronFieldCountError(""), "");
  assert.equal(cronFieldCountError("0 0 6 * * *"), "Enter five cron fields.");
  assert.equal(cronFieldCountError("0 8 * JAN MON#2"), "");
  assert.equal(cronPreview("60 * * * *"), undefined);
});
