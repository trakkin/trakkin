import assert from "node:assert/strict";
import { test } from "node:test";
import type { Field, FieldProfile, Profile } from "#/lib/api/generated/client.ts";
import { dataSafeguards, dataSupport, indirectEffects, listOptions } from "#/lib/presentation/policy.ts";

const writable = (field: Field, clearable = false): FieldProfile => ({ field, clearable, writable: true });
const fields = [
  writable({ kind: "progress", axis: "episode" }),
  writable({ kind: "completed" }),
  writable({ kind: "completions" }),
  writable({ kind: "status" }),
  writable({ kind: "rating" }, true),
  writable({ kind: "started" }, true),
];

const profile = (...fields: FieldProfile[]): Profile => ({
  capabilityProfiles: [{ id: "title", removable: false, creatable: false, appendHistory: false, fields }],
  listEvents: false,
  writeEvents: false,
  firstWatchOnly: false,
  watch: false,
  callbacks: false,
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

test("scalar routes require the same field and history requires append support", () => {
  const left = profile(writable({ kind: "started" }));
  const right = profile(writable({ kind: "finished" }));
  const availability = (data: "dates" | "history") =>
    dataSupport(data, ["left"], ["right"], { left, right }).availability;
  assert.equal(availability("dates"), "unsupported");
  left.listEvents = right.writeEvents = true;
  assert.equal(availability("history"), "unsupported");
  right.capabilityProfiles[0].appendHistory = true;
  right.firstWatchOnly = true;
  assert.equal(availability("history"), "available");
  right.maximumWrites = 0;
  assert.equal(availability("history"), "unsupported");
});

test("indirect effects include derived operations and deduplicate provider explanations", () => {
  const target = profile(...fields);
  target.writeEffects = {
    progress: { affects: ["history"], description: "may record plays" },
    status: { affects: ["progress", "history", "dates"], description: "may record plays" },
  };
  assert.deepEqual(indirectEffects(["progress"], { deriveStatus: true }, target), {
    fields: ["List status", "Start and finish dates", "History"],
    descriptions: ["may record plays"],
  });
  assert.deepEqual(indirectEffects(["progress", "history"], {}, target), { fields: [], descriptions: [] });
});

test("each shared write rule has one control on an applicable data card", () => {
  const settings = dataSafeguards(["progress", "completions", "rating", "status", "dates", "history"], fields);
  assert.deepEqual(
    settings.progress?.map(({ rule }) => rule),
    ["removeCompletion", "deriveStatus"],
  );
  assert.deepEqual(
    settings.rating?.map(({ rule }) => rule),
    ["overwriteRatings", "clearValues"],
  );
  assert.equal(settings.rating?.find(({ rule }) => rule === "clearValues")?.description, "Also applies to dates.");
  assert.deepEqual(
    settings.status?.map(({ rule }) => rule),
    ["regressStatus", "startRepeats"],
  );
  assert.equal(settings.completions?.[0]?.rule, "decreaseCompletions");
  assert.equal(settings.dates, undefined);
  assert.equal(settings.history, undefined);
});

test("protects derived status on Progress and moves shared rules when a data card is deselected", () => {
  const progressOnly = dataSafeguards(["progress"], [writable({ kind: "completed" }), writable({ kind: "status" })]);
  assert.deepEqual(
    progressOnly.progress?.map(({ rule }) => rule),
    ["removeCompletion", "deriveStatus", "regressStatus"],
  );

  const settings = dataSafeguards(["completions", "dates"], fields);
  assert.equal(settings.completions?.[0]?.rule, "decreaseCompletions");
  assert.equal(settings.dates?.[0]?.rule, "clearValues");
  assert.equal(settings.progress, undefined);
  assert.equal(settings.rating, undefined);
});

test("list choices keep source-specific keys and filter read-only destinations", () => {
  const planned: FieldProfile = {
    field: { kind: "membership", list: "planned" },
    list: { label: "Later", semantic: "watchlist", removable: false, autoConsumed: true },
    writable: false,
    clearable: false,
  };
  const weekend = {
    ...writable({ kind: "membership", list: "custom:Weekend" }),
    list: { label: "Weekend", removable: true, autoConsumed: false },
  };
  const library = profile(planned, weekend);
  library.capabilityProfiles.push({ ...library.capabilityProfiles[0], id: "private" });
  const choices = (role: "read" | "write") =>
    listOptions(["a", "b"], { a: library, b: profile(planned) }, new Map(), role);
  assert.deepEqual(
    choices("read").map((option) => option.label),
    ["a · Later · watchlist", "a · Weekend", "b · Later · watchlist"],
  );
  assert.deepEqual(
    choices("write").map((option) => option.key),
    ["custom:Weekend"],
  );
});

test("list options combine restrictions across writable item types regardless of order", () => {
  const weekend = {
    ...writable({ kind: "membership", list: "weekend" }),
    list: { label: "Weekend", removable: true, autoConsumed: false },
  };
  const restricted = { ...weekend, list: { ...weekend.list, removable: false, autoConsumed: true } };
  const library = profile(weekend);
  library.capabilityProfiles.push({ ...library.capabilityProfiles[0], id: "movie", fields: [restricted] });
  const options = () => listOptions(["a"], { a: library }, new Map(), "write");
  const [choice] = options();
  assert.equal(choice.removable, false);
  assert.equal(choice.autoConsumed, true);
  library.capabilityProfiles.reverse();
  assert.deepEqual(options(), [choice]);
  assert.equal(weekend.list.removable, true);
  assert.equal(weekend.list.autoConsumed, false);
});
