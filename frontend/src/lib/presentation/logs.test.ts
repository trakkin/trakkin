import assert from "node:assert/strict";
import { test } from "node:test";
import { inlineFields, logJson } from "#/lib/presentation/logs.ts";

const entry = {
  cursor: "error",
  timestamp: "2030-01-02T03:04:06.123Z",
  level: "ERROR",
  target: "trakkin::database",
  fields: {
    message: '"Database unavailable"',
    detail: '"First line\\nSecond line"',
    attempts: "3",
    nested: '{"ordinal":18446744073709551615}',
  },
  span: { name: '"database.start"' },
  spans: [{ name: '"http.request"', "request.id": '"request-1"' }],
};

test("a copied log keeps every value as it was written", () => {
  const json = logJson(entry);
  assert.ok(json.includes('"nested":{"ordinal":18446744073709551615}'));
  const { fields, span, spans, ...rest } = JSON.parse(json);
  assert.deepEqual(rest, { timestamp: entry.timestamp, level: "ERROR", target: "trakkin::database" });
  assert.equal(fields.detail, "First line\nSecond line");
  assert.equal(fields.attempts, 3);
  assert.deepEqual(span, { name: "database.start" });
  assert.deepEqual(spans, [{ name: "http.request", "request.id": "request-1" }]);
});

test("inline fields leave out the message and quote only text with spaces", () => {
  assert.deepEqual(inlineFields(entry), [
    ["detail", '"First line\\nSecond line"'],
    ["attempts", "3"],
    ["nested", '{"ordinal":18446744073709551615}'],
    ["span.name", "database.start"],
    ["spans", '[{"name":"http.request","request.id":"request-1"}]'],
  ]);
});
