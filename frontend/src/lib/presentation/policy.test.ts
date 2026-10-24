import assert from "node:assert/strict";
import { test } from "node:test";
import type { Field, FieldProfile, Profile } from "$/lib/api/generated/client";
import { dataSafeguards, dataSupport } from "$/lib/presentation/policy";

const writable = (field: Field): FieldProfile => ({ field, writable: true, clearable: false });
const fields = [writable({ kind: "progress", axis: "episode" }), writable({ kind: "completed" })];

const profile = (...fields: FieldProfile[]): Profile => ({
  capabilityProfiles: [{ id: "title", creatable: false, fields }],
  maximumWrites: 1,
  lookupNamespaces: [],
});

test("support counts only directional routes, never a counter as individual evidence", () => {
  const profiles = {
    flag: profile(fields[1]),
    count: profile(fields[0]),
    target: profile(fields[1]),
    other: profile(fields[0]),
    offline: "unavailable" as const,
  };
  const support = (sources: string[], targets: string[]) => dataSupport("progress", sources, targets, profiles);
  assert.equal(support(["flag"], ["other"]).availability, "available");
  assert.equal(support(["count"], ["target"]).availability, "unsupported");
  assert.equal(support(["flag"], ["target", "other"]).availability, "available");
  assert.equal(support(["flag", "count"], ["target"]).sources.capable, 1);
  const mixed = support(["count"], ["other", "target"]);
  assert.equal(mixed.availability, "unsupported");
  assert.equal(mixed.destinations.capable, 1);
  assert.equal(support(["offline"], ["target"]).availability, "unknown");
  assert.equal(support(["count"], ["target", "offline"]).availability, "unsupported");
});

test("write rules appear only for selected data that a destination can change", () => {
  const settings = dataSafeguards(["progress"], fields);
  assert.equal(settings.progress?.[0]?.rule, "removeCompletion");
  assert.deepEqual(dataSafeguards(["progress"], [fields[0]]), {});
});
