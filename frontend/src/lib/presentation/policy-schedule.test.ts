import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { cronFieldCountError, cronParts, cronPreview, updateCronPart } from "#/lib/presentation/policy-schedule.ts";

const now = new Date("2026-12-07T00:00:00Z");

test("uses the host UTC schedule examples", () => {
  const vectors: [string, string, string | null][] = JSON.parse(
    readFileSync(new URL("../../../../backend/tests/fixtures/schedule.json", import.meta.url), "utf8"),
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

test("previews a five-field expression in UTC", () => {
  const preview = cronPreview("5 4 * * *", now);
  assert.equal(preview?.description, "At 04:05.");
  assert.equal(preview?.next?.toISOString(), "2026-12-07T04:05:00.000Z");
  assert.equal(cronPreview("0 4 15 * MON", now)?.next?.toISOString(), "2026-12-07T04:00:00.000Z");
  assert.equal(cronPreview("60 * * * *", now), undefined);
});

test("accepts a blank timer and checks incomplete expressions before submission", () => {
  assert.equal(cronFieldCountError(""), "");
  assert.equal(cronFieldCountError("0 0 6 * * *"), "Enter five cron fields.");
  assert.equal(cronFieldCountError("0 8 * JAN MON#2"), "");
});
