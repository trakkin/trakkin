import type { Finding, FindingItem, Policy, Run } from "$/lib/api/generated/client";
import { utf8Hex } from "$/lib/api/scalars";
import { connection, fallback, json, mockApi, runId, source, sourceId, timestamp } from "$tests/support/api";
import { expect, expectNoHorizontalOverflow, test } from "$tests/support/app";
import { catalogEntry, catalogPage } from "$tests/support/catalog";

const destination = "22222222-3333-4444-5555-666666666666";
const policy: Policy = {
  id: "22222222-2222-3333-3333-444444444444",
  revision: 2,
  draft: {
    enabled: true,
    name: "Library merge",
    review: true,
    schedule: { kind: "manual" },
    request: { sources: [sourceId], destinations: [destination] },
  },
};
const run: Run = {
  reviewToken: "review-token",
  id: runId,
  policyId: policy.id,
  name: policy.draft.name,
  status: "previewed",
  trigger: "manual",
  createdAt: Date.parse(timestamp),
  findingCount: 2051,
  writeCount: 0,
};
const group: Finding = {
  id: "33333333-3333-4333-8333-333333333333",
  runId,
  policyId: policy.id,
  runName: run.name,
  createdAt: run.createdAt,
  kind: "no_destination_match",
  sourceId,
  count: 2051,
};
const first = {
  position: 1,
  title: "First light",
  itemKey: "episode/start",
  reference: "example.library://episode/start",
} satisfies FindingItem;

test("loads grouped findings on demand and saves an explicit item mapping", async ({ page }) => {
  const reads: (string | null)[] = [];
  let searches = 0;
  let saved = 0;
  const sourceItem = catalogEntry(first.title, first.itemKey);
  sourceItem.item.addresses = [];
  await mockApi(page, async (route) => {
    const { pathname, searchParams } = new URL(route.request().url());
    if (pathname === "/api/v1/connections")
      return json(route, [
        {
          ...connection,
          sources: [
            { ...source, displayName: "Source library" },
            { ...source, id: destination, displayName: "Destination library" },
          ],
        },
      ]);
    if (pathname === "/api/v1/sync/policies") return json(route, [policy]);
    if (pathname === "/api/v1/sync/findings") {
      expect([null, runId]).toContain(searchParams.get("runId"));
      return json(route, { groups: [group], nextCursor: null });
    }
    if (pathname === `/api/v1/sync/runs/${runId}`) return json(route, { run, writes: [] });
    if (pathname === `/api/v1/sync/findings/${group.id}/items`) {
      const cursor = searchParams.get("cursor");
      reads.push(cursor);
      return json(route, {
        items: cursor ? [{ position: 2, title: "Second light", itemKey: "episode/next" }] : [first],
        nextCursor: cursor ? null : 1,
      });
    }
    if (pathname === `/api/v1/sources/${sourceId}/items`) return json(route, catalogPage([sourceItem]));
    if (pathname === `/api/v1/sources/${sourceId}/items/${utf8Hex(first.itemKey)}`) return json(route, sourceItem.item);
    if (pathname === `/api/v1/sources/${destination}/items`) {
      expect(searchParams.get("search")).toBe("First light");
      searches++;
      return json(
        route,
        catalogPage([
          catalogEntry("First light in destination", "episode/42"),
          catalogEntry("First light collection", "collection/42", true),
        ]),
      );
    }
    if (pathname === "/api/v1/mappings/state") return json(route, { fingerprint: "reviewed" });
    if (pathname === "/api/v1/mappings" && route.request().method() === "POST") {
      expect(route.request().postDataJSON()).toEqual({
        expectedFingerprint: "reviewed",
        record: "example.library://episode/start <=> dev.trakkin.fixture://episode/42",
      });
      saved++;
      return json(route, { fingerprint: "updated" });
    }
    return fallback(route);
  });

  await page.goto("/synchronization");
  await page.getByRole("tab", { name: "Findings", exact: true }).click();
  await expect(page).toHaveURL(/tab=findings/);
  const latest = page.getByRole("region", { name: "Latest findings" });
  const summary = latest.getByRole("button", { name: /No destination match/ });
  await expect(summary).toContainText("2,051 items");
  await expect(summary).toHaveAttribute("aria-expanded", "false");
  expect(reads).toEqual([]);
  await summary.click();
  const detailsList = latest.getByRole("list", { name: "Finding details" });
  await expect(summary).toHaveAttribute("aria-expanded", "true");
  await expect(detailsList.getByText("First light", { exact: true })).toBeVisible();
  await expect(latest.getByText("1 of 2,051", { exact: true })).toBeVisible();
  const itemActions = detailsList.getByRole("button", { name: "Actions for First light" });
  await itemActions.click();
  const menu = page.getByRole("menu");
  await expect(menu.getByRole("menuitem", { name: "Find mappings" })).toHaveAttribute("href", /endpoint=example/);
  await expect(menu.getByRole("menuitem", { name: "Open library" })).toHaveAttribute(
    "href",
    new RegExp(`source=${sourceId}`),
  );
  await page.keyboard.press("Escape");
  await expect(itemActions).toBeFocused();
  await latest.getByRole("button", { name: "Load more items" }).click();
  await expect(detailsList.getByText("Second light", { exact: true })).toBeVisible();
  await expect(latest.getByText("2 of 2,051", { exact: true })).toBeVisible();
  expect(reads).toEqual([null, "1"]);
  await latest.getByRole("button", { name: "Map item" }).click();
  const mapping = latest.getByRole("region", { name: "Create item mapping" });
  expect(searches).toBe(0);
  await mapping.getByRole("button", { name: "Search", exact: true }).click();
  await mapping.getByRole("button", { name: "Matching destination item" }).click();
  await expect(page.getByRole("option", { name: /First light collection/ })).toBeVisible();
  await page.getByRole("option", { name: /First light in destination/ }).click();
  expect(saved).toBe(0);
  await mapping.getByRole("button", { name: "Save mapping" }).click();
  await expect(mapping.getByRole("status")).toHaveText("Mapping saved. Preview the policy again to check the match.");
  expect(saved).toBe(1);
  await latest.getByRole("button", { name: "Open run" }).click();
  const drawer = page.getByRole("dialog", { name: run.name });
  const runFindings = drawer.getByRole("region", { name: "Run findings" });
  await runFindings.getByRole("button", { name: /No destination match/ }).click();
  const details = runFindings.getByRole("list", { name: "Finding details" });
  await expect(details).toBeVisible();
  const actions = details.getByRole("button", { name: "Actions for First light" });
  const openLibrary = menu.getByRole("menuitem", { name: "Open library" });
  await actions.click();
  await expect(openLibrary).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(menu).toHaveCount(0);
  await expect(drawer).toBeVisible();
  await expectNoHorizontalOverflow(page);
  await actions.press("ArrowDown");
  await expect(openLibrary).toBeFocused();
  await openLibrary.press("Enter");
  await expect(page.getByRole("region", { name: "Catalog filters" })).toBeVisible();
});

test("run history pages and cancels requests for an abandoned filter", async ({ page }) => {
  const releasePending = Promise.withResolvers<void>();
  const pendingFilter = (url: string) => new URL(url).searchParams.get("status") === "awaiting_review";
  const olderRun = {
    ...run,
    id: "33333333-3333-4333-8333-333333333334",
    name: "Older run",
    status: "failed",
    createdAt: run.createdAt - 86_400_000,
  };
  await mockApi(page, async (route) => {
    const { pathname, searchParams } = new URL(route.request().url());
    if (pathname === "/api/v1/connections") return json(route, []);
    if (pathname === "/api/v1/sync/policies") return json(route, [policy]);
    if (pathname === "/api/v1/sync/runs") {
      if (pendingFilter(route.request().url())) {
        await releasePending.promise;
        return json(route, { runs: [], nextCursor: null });
      }
      const cursor = searchParams.get("cursor");
      if (searchParams.get("status") === "failed" || cursor === run.id)
        return json(route, { runs: [olderRun], nextCursor: null });
      return json(route, { runs: [run], nextCursor: run.id });
    }
    return fallback(route);
  });
  await page.goto("/synchronization");
  const history = page.getByRole("region", { name: "Run history" });
  await expect(history.getByRole("button", { name: /Library merge/ })).toContainText("2,051 findings");
  await history.getByRole("button", { name: "Load older runs" }).click();
  await expect(history.getByRole("button", { name: /Older run/ })).toBeVisible();
  const statusFilter = history.getByRole("button", { name: "Filter runs by status" });
  try {
    await statusFilter.click();
    const pending = page.waitForRequest((request) => pendingFilter(request.url()));
    await page.getByRole("option", { name: "Awaiting review", exact: true }).click();
    const request = await pending;
    await statusFilter.click();
    const aborted = page.waitForEvent("requestfailed", (failed) => failed === request);
    await page.getByRole("option", { name: "Failed", exact: true }).click();
    await aborted;
  } finally {
    releasePending.resolve();
  }
  await expect(history.getByRole("button", { name: /Older run/ })).toBeVisible();
  await expect(history.getByRole("button", { name: /Library merge/ })).toHaveCount(0);
  await expectNoHorizontalOverflow(page);
});
