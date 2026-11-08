import type { Activity, ActivityDetail } from "$/lib/api/generated/client";
import { apiError, connectionId, fallback, json, mockApi, runId, sourceId, timestamp } from "$tests/support/api";
import { expect, expectNoHorizontalOverflow, test } from "$tests/support/app";

const observed: Activity = {
  id: "11111111-1111-4111-8111-111111111111",
  kind: "change",
  status: "observed",
  title: "First light",
  occurredAt: Date.parse(timestamp),
  sourceId,
  sourceName: "Television",
  connectionId,
  connectionName: "Primary connection",
  itemKey: "episode/1",
};
const detail: ActivityDetail = {
  event: observed,
  evidence: {
    kind: "change",
    data: {
      previousTracking: true,
      tracking: true,
      fields: [
        {
          before: { field: { kind: "completed" }, value: { kind: "flag", value: false } },
          after: { field: { kind: "completed" }, value: { kind: "flag", value: true } },
        },
        {
          before: { field: { kind: "progress", axis: "position" }, value: { kind: "count", value: 1 } },
          after: { field: { kind: "progress", axis: "position" }, value: { kind: "count", value: 2 } },
          beforeCounter: { field: "position", axis: "episode", reference: "local://1", ticksPerUnit: 2 },
          afterCounter: { field: "position", axis: "episode", reference: "local://1", ticksPerUnit: 3 },
        },
      ],
    },
  },
};

test("inspecting observed changes preserves the timeline", async ({ page }) => {
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/activity")
      return json(route, {
        events: [observed, { ...observed, id: "22222222-2222-4222-8222-222222222222", title: "Second light" }],
        nextCursor: null,
      });
    if (path === `/api/v1/activity/${observed.id}`) return json(route, detail);
    return fallback(route);
  });
  await page.goto("/activity");
  const row = page.getByRole("button", { name: `View activity: ${observed.title}` });
  await expect(row).toBeVisible();
  const dateHeading = page.getByRole("heading", { level: 2 });
  await expect(dateHeading).toBeVisible();
  await expect(dateHeading).toContainText("2 events");
  await expect(row).toContainText("Primary connection");
  await expect(row).toContainText("Library change");
  await row.click();
  const drawer = page.getByRole("dialog", { name: "Activity details" });
  const changes = drawer.getByRole("region", { name: "Observed changes" });
  await expect(changes.getByText("Completed", { exact: true })).toBeVisible();
  await expect(changes.getByRole("definition")).toHaveText([
    "Before: No",
    "After: Yes",
    "Before: 0.5 episode (1 tick)",
    "After: 2/3 episode (2 ticks)",
  ]);
  await drawer.getByText("Technical details").click();
  await expect(drawer.getByText("episode/1", { exact: true })).toBeVisible();
  await expect(drawer.getByLabel("Recorded event data")).toContainText('"kind": "completed"');
  await drawer.getByRole("button", { name: "Close activity details" }).click();
  await expect(row).toBeVisible();
  await expectNoHorizontalOverflow(page);
});

test("closing the activity drawer returns focus to its event", async ({ page }) => {
  const event = { ...observed, title: "Another story", kind: "write", status: "review", runId };
  await mockApi(page, async (route) => {
    const { pathname } = new URL(route.request().url());
    if (pathname === "/api/v1/activity") return json(route, { events: [event] });
    if (pathname === `/api/v1/activity/${event.id}`) return json(route, { event, evidence: null });
    return fallback(route);
  });
  await page.goto("/activity");
  await page.getByRole("button", { name: "View activity: Another story" }).click();
  const drawer = page.getByRole("dialog", { name: "Activity details" });
  await expect(drawer.getByRole("heading", { name: "Another story" })).toBeVisible();
  await expect(drawer.getByRole("link", { name: "Open library catalog" })).toBeInViewport();
  await expect(drawer.getByRole("link", { name: "Review synchronization run" })).toHaveAttribute(
    "href",
    `/synchronization?run=${runId}`,
  );
  await page.keyboard.press("Escape");
  await expect(page.getByRole("button", { name: "View activity: Another story" })).toBeFocused();
});

test("retrying an earlier page keeps the visible timeline and resets when the filter changes", async ({ page }) => {
  let failed = false;
  await mockApi(page, async (route) => {
    const { pathname, searchParams } = new URL(route.request().url());
    if (pathname !== "/api/v1/activity") return fallback(route);
    if (searchParams.get("filter") === "attention") {
      expect(searchParams.has("cursor")).toBe(false);
      return json(route, { events: [] });
    }
    if (searchParams.get("cursor") !== "earlier") return json(route, { events: [observed], nextCursor: "earlier" });
    if (!failed) {
      failed = true;
      return apiError(route, 503, "unavailable", "Earlier activity unavailable");
    }
    return json(route, { events: [{ ...observed, id: "earlier", title: "Previous show" }] });
  });
  await page.goto("/activity");
  const earlier = page.getByRole("button", { name: "Earlier activity" });
  await earlier.click();
  const alert = page.getByRole("alert");
  await expect(alert).toContainText("Earlier activity unavailable");
  await expect(page.getByRole("button", { name: `View activity: ${observed.title}` })).toBeVisible();
  await alert.getByRole("button", { name: "Retry" }).click();
  await expect(page.getByRole("button", { name: /^View activity:/ })).toHaveCount(2);
  await expect(earlier).toHaveCount(0);
  await page.getByRole("button", { name: "Activity filter" }).click();
  await page.getByRole("option", { name: "Needs attention" }).click();
  await expect(page.getByText("No matching activity")).toBeVisible();
  await expect(page.getByRole("button", { name: /^View activity:/ })).toHaveCount(0);
});

test("history keeps provider dates and links opaque references to exact mapping searches", async ({ page }) => {
  const event: Activity = { ...observed, kind: "event", summary: "Completed" };
  const reference = "example.library://item/1 + 2&3";
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/activity") return json(route, { events: [event] });
    if (path === "/api/v1/activity/" + event.id)
      return json(route, {
        event,
        evidence: {
          kind: "event",
          data: { kind: "completed", references: [reference], time: { kind: "date", value: "2029-12-31" } },
        },
      } satisfies ActivityDetail);
    return fallback(route);
  });
  await page.goto("/activity");
  await page.getByRole("button", { name: "View activity: First light" }).click();
  const drawer = page.getByRole("dialog", { name: "Activity details" });
  await expect(drawer.locator("time")).toHaveText("2029-12-31");
  const link = drawer.getByRole("link", { name: reference });
  const url = new URL((await link.getAttribute("href"))!, page.url());
  expect(url.pathname).toBe("/mappings");
  expect(url.searchParams.get("endpoint")).toBe(reference);
});

test("opens the completed run from an earlier request for review", async ({ page }) => {
  const name = "Library sync";
  const event: Activity = {
    id: observed.id,
    kind: "run",
    status: "awaiting_review",
    runId,
    title: name,
    occurredAt: observed.occurredAt,
  };
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/connections") return json(route, []);
    if (path === "/api/v1/activity") return json(route, { events: [event], nextCursor: null });
    if (path === `/api/v1/activity/${event.id}`)
      return json(route, {
        event,
        evidence: {
          kind: "run",
          data: { status: "completed", trigger: "manual", writes: { skipped: 1 }, findings: [], findingCount: 0 },
        },
      } satisfies ActivityDetail);
    if (path === `/api/v1/sync/runs/${runId}`)
      return json(route, {
        run: {
          id: runId,
          name,
          status: "completed",
          trigger: "manual",
          findingCount: 0,
          writeCount: 0,
          createdAt: Date.parse(timestamp),
        },
        writes: [],
      });
    return fallback(route);
  });
  await page.goto("/activity");
  await page.getByRole("button", { name: `View activity: ${event.title}` }).click();
  await expect(page.getByRole("region", { name: "Current run" })).toContainText("Completed");
  await page.getByRole("link", { name: "View synchronization run" }).click();
  await expect(page.getByRole("dialog", { name }).getByRole("heading", { name })).toBeVisible();
  await page.getByRole("button", { name: "Close run" }).click();
  await expect(page).not.toHaveURL(/\?run=/);
});

test("shows the scan failure once and keeps the technical details", async ({ page }) => {
  const scan = {
    ...observed,
    kind: "scan",
    status: "failed",
    summary: "Provider timed out",
    title: "Television",
  } satisfies Activity;
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/activity") return json(route, { events: [scan], nextCursor: null });
    if (path === `/api/v1/activity/${scan.id}`)
      return json(route, {
        event: scan,
        evidence: { kind: "scan", data: { scanId: "scan-1", itemCount: 3 } },
      } satisfies ActivityDetail);
    return fallback(route);
  });
  const row = page.getByRole("button", { name: "View activity: Television" });
  await page.goto("/activity");
  await expect(row.getByText(scan.summary)).toBeVisible();
  await row.click();
  const drawer = page.getByRole("dialog", { name: "Activity details" });
  await expect(drawer.getByText("3 items scanned")).toBeVisible();
  await expect(drawer.getByText(scan.summary, { exact: true })).toHaveCount(1);
  await drawer.getByText("Technical details").click();
  await expect(drawer.getByText("scan-1", { exact: true })).toBeVisible();
});
