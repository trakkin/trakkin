import type { Activity } from "$/lib/api/generated/client";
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

test("the timeline groups activity by day", async ({ page }) => {
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/activity")
      return json(route, {
        events: [observed, { ...observed, id: "22222222-2222-4222-8222-222222222222", title: "Second light" }],
        nextCursor: null,
      });
    return fallback(route);
  });
  await page.goto("/activity");
  const row = page.getByRole("link", { name: observed.title });
  await expect(row).toBeVisible();
  const dateHeading = page.getByRole("heading", { level: 2 });
  await expect(dateHeading).toBeVisible();
  await expect(dateHeading).toContainText("2 events");
  await expect(row).toContainText("Primary connection");
  await expect(row).toContainText("Library change");
  await expectNoHorizontalOverflow(page);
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
  await expect(page.getByRole("link", { name: observed.title })).toBeVisible();
  await alert.getByRole("button", { name: "Retry" }).click();
  await expect(page.getByRole("link", { name: "Previous show" })).toBeVisible();
  await expect(earlier).toHaveCount(0);
  await page.getByRole("button", { name: "Activity filter" }).click();
  await page.getByRole("option", { name: "Needs attention" }).click();
  await expect(page.getByText("No matching activity")).toBeVisible();
  await expect(page.getByRole("link", { name: observed.title })).toHaveCount(0);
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
  await page.getByRole("link", { name: event.title }).click();
  await expect(page.getByRole("dialog", { name }).getByRole("heading", { name })).toBeVisible();
  await page.getByRole("button", { name: "Close run" }).click();
  await expect(page).not.toHaveURL(/\?run=/);
});
