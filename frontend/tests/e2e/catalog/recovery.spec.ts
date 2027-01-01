import { expect, test } from "#tests/support/app.ts";
import { catalogEntry, catalogPage } from "#tests/support/catalog.ts";
import { connection, connectionId, fallback, json, mockApi, runId, source, sourceId } from "#tests/support/legacy.ts";

const library = `/api/v1/sources/${sourceId}`;
const run = {
  id: runId,
  reviewToken: "current",
  status: "completed",
  trigger: "recovery",
  name: "Restore library",
  writeCount: 0,
  findingCount: 0,
  createdAt: 1,
};
const rating = { field: { kind: "rating" }, value: { kind: "rating", value: "8" } };

test("library recovery shows partial coverage and queues a reviewed comparison", async ({ page }) => {
  let queued = false;
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/connections") return json(route, [{ ...connection, sources: [source] }]);
    if (path === library + "/items") return json(route, catalogPage([catalogEntry("Northstar", "movie/1")]));
    if (path === library + "/checkpoints")
      return json(route, [
        { id: "new", capturedAt: 23, complete: false, revision: 7, providerVersion: "2.0" },
        { id: "old", capturedAt: 12, complete: true, revision: 2, providerVersion: "1.0", scanId: "scan" },
      ]);
    if (path === "/api/v1/sync/recoveries") {
      expect(route.request().postDataJSON()).toEqual({
        target: { kind: "library", source: sourceId, checkpoint: "old" },
        protection: "until_sources_change",
        includeRemovals: false,
      });
      queued = true;
      return json(route, { run, writes: [] });
    }
    if (path === "/api/v1/sync/runs/" + runId) return json(route, { run, writes: [] });
    return fallback(route);
  });
  await page.goto(`/catalog?connection=${connectionId}&source=${sourceId}`);
  await page.getByRole("button", { name: "Recovery", exact: true }).click();
  await expect(page.getByRole("button", { name: /Partial/ })).toBeDisabled();
  await page.getByRole("button", { name: /Revision 2/ }).click();
  await page.getByRole("button", { name: "Preview library restore" }).click();
  await expect(page.getByRole("dialog", { name: "Restore library" })).toBeVisible();
  expect(queued).toBe(true);
});

test("removed entry history retains saved fields across provider versions", async ({ page }) => {
  const entry = catalogEntry("Northstar", "movie/1");
  const note = { field: { kind: "note" }, value: { kind: "text", value: "Keep current note" } };
  const version = {
    revision: 7,
    retired: false,
    validUntil: 8,
    observedAt: 10,
    providerVersion: "1.0",
    item: { ...entry.item, state: { tracked: true, fields: [note, rating] } },
  };
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/connections") return json(route, [{ ...connection, sources: [source] }]);
    if (path === library + "/items") return json(route, catalogPage([]));
    if (path === library + "/checkpoints") return json(route, []);
    if (path === library + "/versions") return json(route, [version]);
    if (path.endsWith("/locks")) {
      if (route.request().method() === "DELETE") {
        expect(route.request().postDataJSON()).toEqual({ kind: "tracking" });
        return route.fulfill({ status: 204 });
      }
      return json(route, [{ value: { field: { kind: "tracking" } } }]);
    }
    if (path === "/api/v1/sync/recoveries") {
      expect(route.request().postDataJSON().target).toEqual({
        kind: "item",
        source: sourceId,
        key: "movie/1",
        revision: 7,
        fields: [{ kind: "rating" }],
      });
      return json(route, { run, writes: [] });
    }
    if (path === "/api/v1/sync/runs/" + runId) return json(route, { run, writes: [] });
    return fallback(route);
  });
  await page.goto(`/catalog?connection=${connectionId}&source=${sourceId}`);
  await page.getByRole("button", { name: "Recovery", exact: true }).click();
  await page.getByRole("tab", { name: "Removed entries" }).click();
  await page.getByRole("button", { name: "Northstar" }).click();
  await page.getByRole("button", { name: /Revision 7/ }).click();
  const ratingField = page.getByRole("checkbox", { name: /Rating/ });
  await expect(ratingField).toBeChecked();
  await expect(page.getByRole("button", { name: "Preview item restore" })).toBeDisabled();
  await page.getByRole("button", { name: "Unlock entry" }).click();
  await expect(page.getByRole("button", { name: "Preview item restore" })).toBeEnabled();
  await page.getByRole("checkbox", { name: /Keep current note/ }).click();
  await ratingField.click();
  const preview = page.getByRole("button", { name: "Preview item restore" });
  await expect(preview).toBeDisabled();
  await ratingField.click();
  await preview.click();
  await expect(page).toHaveURL(/synchronization\?run=/);
});

test("entry removal requires an explicit confirmation and a current review", async ({ page }) => {
  let reviewed = false;
  const write = {
    id: "remove",
    artwork: { portrait: null, square: null, landscape: null },
    position: [],
    sourcePosition: [],
    undated: false,
    status: "review",
    attempts: 0,
    document: {
      destination: sourceId,
      title: "Northstar",
      itemKey: "movie/1",
      references: [],
      fields: [],
      before: [rating],
      contributors: [],
      operation: "remove",
      origin: "recovery",
      effects: [],
    },
  };
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/sync/runs/" + runId)
      return json(route, {
        run: { ...run, status: "awaiting_review", writeCount: 1 },
        impact: { pending: 1, entryRemovals: 1 },
        writes: [write],
      });
    if (path === `/api/v1/sync/runs/${runId}/review`) {
      expect(route.request().postDataJSON()).toEqual({
        reviewToken: "current",
        writes: ["remove"],
        decision: { action: "confirm_removal" },
      });
      reviewed = true;
      return json(route, {
        run: { ...run, writeCount: 1 },
        impact: { pending: 0 },
        writes: [{ ...write, status: "applied" }],
      });
    }
    return fallback(route);
  });
  await page.goto(`/synchronization?run=${runId}`);
  await expect(page.getByRole("button", { name: "Approve all changes" })).toBeDisabled();
  await page.getByRole("button", { name: "Review removal" }).click();
  expect(reviewed).toBe(false);
  await page.getByRole("button", { name: "Confirm removal" }).click();
  await expect.poll(() => reviewed).toBe(true);
  await page.getByText("Undo changes", { exact: true }).click();
  await expect(page.getByRole("button", { name: "Preview undo" })).toBeVisible();
});

test("an unavailable library keeps its saved titles readable without a provider", async ({ page }) => {
  const item = catalogEntry("Northstar", "movie/1").item;
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/connections")
      return json(route, [{ ...connection, sources: [{ ...source, availability: "removed" }] }]);
    if (path === library + "/checkpoints") return json(route, []);
    if (path === library + "/versions")
      return json(route, [
        {
          revision: 7,
          observedAt: 10,
          retired: false,
          providerVersion: "1.0",
          item: { ...item, state: { tracked: true, fields: [rating] } },
        },
      ]);
    return fallback(route);
  });
  await page.goto("/catalog");
  await page.getByText("History for unavailable or unselected libraries").click();
  await page.getByRole("button", { name: "Recovery", exact: true }).click();
  await page.getByRole("tab", { name: "Saved entries" }).click();
  await page.getByRole("button", { name: "Northstar" }).click();
  await page.getByRole("button", { name: /Revision 7/ }).click();
  await expect(page.getByRole("checkbox", { name: /Rating/ })).toBeVisible();
  await expect(page.getByRole("button", { name: "Preview item restore" })).toBeDisabled();
});
