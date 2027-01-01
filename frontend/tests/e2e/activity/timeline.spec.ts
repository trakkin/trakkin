import type { Activity, ActivityDetail } from "#/lib/api/generated/client.ts";
import { utf8Hex } from "#/lib/api/scalars.ts";
import { apiError, mockApi, reply } from "#tests/support/api.ts";
import { expect, inspector, test } from "#tests/support/app.ts";
import { catalogEntry, catalogPage, noArtwork } from "#tests/support/catalog.ts";
import { connection, connectionId, libraryId } from "#tests/support/connections.ts";
import { runDetail, runId } from "#tests/support/synchronization.ts";

function activity(overrides: Partial<Activity> = {}): Activity {
  return {
    id: "change",
    kind: "change",
    status: "observed",
    title: "First light",
    occurredAt: Date.parse("2030-01-02T03:04:05Z"),
    sourceId: libraryId,
    sourceName: "Television",
    connectionId,
    connectionName: "Primary connection",
    itemKey: "episode/1",
    artwork: noArtwork,
    providerIcon: null,
    ...overrides,
  };
}

function timeline(event: Activity, evidence: ActivityDetail["evidence"]) {
  return {
    "GET /activity": { events: [event], nextCursor: null },
    "GET /activity/*": { event, evidence } satisfies ActivityDetail,
  };
}

test("a day can be folded and a library change shows its values before and after", async ({ page }) => {
  const portrait = `/api/v1/sources/${libraryId}/items/${utf8Hex("show")}/artwork/portrait`;
  const progress = { kind: "progress" as const, axis: "position" };
  const counter = { field: "position", axis: "episode", reference: "local://1" };
  const event = activity({ artwork: { ...noArtwork, portrait } });
  const routes = timeline(event, {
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
          before: { field: progress, value: { kind: "count", value: 1 } },
          after: { field: progress, value: { kind: "count", value: 2 } },
          beforeCounter: { ...counter, ticksPerUnit: 2 },
          afterCounter: { ...counter, ticksPerUnit: 3 },
        },
      ],
    },
  });
  await mockApi(page, {
    ...routes,
    "GET /activity": { events: [event, activity({ id: "second", title: "Second light" })], nextCursor: null },
    "GET /sources/*/items/*/artwork/*": reply({
      contentType: "image/svg+xml",
      body: '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 30"><rect width="20" height="30"/></svg>',
    }),
  });
  await page.goto("/activity");
  const row = page.getByRole("button", { name: "View activity: First light" });
  const day = page.getByRole("heading", { level: 2, name: /2 events/ });
  await day.getByRole("button").click();
  await expect(row).toBeHidden();
  await day.getByRole("button").click();
  await expect(row).toContainText("Primary connection");
  await expect(row.locator("img").first()).toHaveAttribute("src", portrait);
  await row.click();
  const drawer = page.getByRole("dialog", { name: "Activity details" });
  await expect(drawer.getByRole("region", { name: "Observed changes" }).getByRole("definition")).toHaveText([
    "Before: No",
    "After: Yes",
    "Before: 0.5 episode (1 tick)",
    "After: 2/3 episode (2 ticks)",
  ]);
  await drawer.getByText("Technical details").click();
  await expect(drawer.getByText("episode/1", { exact: true })).toBeVisible();
});

test("the details step through the visible events and return focus to the last one", async ({ page }) => {
  const events = [
    activity(),
    activity({ id: "second", title: "Another story", kind: "write", status: "review", runId }),
  ];
  await mockApi(page, {
    "GET /activity": { events },
    "GET /activity/*": ({ params }) => ({ event: events.find(({ id }) => id === params[0]), evidence: null }),
  });
  await page.goto("/activity");
  await page.getByRole("button", { name: "View activity: First light" }).click();
  const drawer = page.getByRole("dialog", { name: "Activity details" });
  await expect(drawer.getByRole("button", { name: "Previous activity" })).toBeDisabled();
  await drawer.getByRole("button", { name: "Next activity" }).click();
  await expect(drawer.getByRole("heading", { name: "Another story" })).toBeVisible();
  await expect(drawer.getByRole("button", { name: "Next activity" })).toBeDisabled();
  await expect(drawer.getByRole("link", { name: "Open item in catalog" })).toBeInViewport();
  await expect(drawer.getByRole("link", { name: "Review synchronization run" })).toHaveAttribute(
    "href",
    `/synchronization?run=${runId}`,
  );
  await page.keyboard.press("ArrowLeft");
  await expect(drawer.getByText("1 / 2")).toBeVisible();
  await page.keyboard.press("ArrowRight");
  await expect(drawer.getByText("2 / 2")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("button", { name: "View activity: Another story" })).toBeFocused();
});

test("a date range covers complete local days together with filters and earlier pages", async ({ page }) => {
  await page.clock.setFixedTime(new Date("2026-03-15T12:00:00Z"));
  const queries: Record<string, string>[] = [];
  const bounds = await page.evaluate(() => ({
    from: String(new Date(2026, 1, 28).getTime()),
    until: String(new Date(2026, 2, 3).getTime()),
  }));
  await mockApi(page, {
    "GET /activity": ({ query }) => {
      queries.push(Object.fromEntries(query));
      if (query.has("cursor") || query.get("filter") === "review") return { events: [] };
      return { events: [activity()], nextCursor: "earlier" };
    },
  });
  await page.goto("/activity");
  const trigger = page.getByRole("button", { name: /^Date range:/ });
  const picker = page.getByRole("dialog", { name: "Date range" });
  const apply = picker.getByRole("button", { name: "Apply" });
  await trigger.click();
  await picker.getByRole("button", { name: /previous month/i }).click();
  await picker.locator('[data-range-calendar-day][data-value="2026-02-28"]').click();
  await expect(apply).toBeDisabled();
  await picker.getByRole("button", { name: /next month/i }).click();
  await picker.locator('[data-range-calendar-day][data-value="2026-03-02"]').click();
  await apply.click();
  await expect.poll(() => queries).toEqual([{ filter: "highlights" }, { filter: "highlights", ...bounds }]);
  await page.getByRole("button", { name: "Load older activity" }).click();
  await expect.poll(() => queries.at(-1)).toEqual({ filter: "highlights", cursor: "earlier", ...bounds });
  await page.getByRole("combobox", { name: "Activity filter" }).click();
  await page.getByRole("option", { name: "Ready for review" }).click();
  await expect(page.getByText("No matching activity")).toBeVisible();
  expect(queries.at(-1)).toEqual({ filter: "review", ...bounds });
  await trigger.click();
  await picker.getByRole("button", { name: "Clear dates" }).click();
  await expect.poll(() => queries.at(-1)).toEqual({ filter: "review" });
});

test("earlier activity can be retried while the timeline stays visible", async ({ page }) => {
  let failed = false;
  await mockApi(page, {
    "GET /activity": ({ query }) => {
      if (query.get("filter") === "attention") {
        expect(query.has("cursor")).toBe(false);
        return { events: [] };
      }
      if (!query.has("cursor")) return { events: [activity()], nextCursor: "earlier" };
      if (failed) return { events: [activity({ id: "earlier", title: "Previous show" })] };
      failed = true;
      return apiError(503, "unavailable", "Earlier activity unavailable");
    },
  });
  await page.goto("/activity");
  const rows = page.getByRole("button", { name: /^View activity:/ });
  const earlier = page.getByRole("button", { name: "Load older activity" });
  const alert = page.getByRole("alert");
  await earlier.click();
  await expect(alert).toContainText("Earlier activity unavailable");
  await expect(rows).toHaveCount(1);
  await alert.getByRole("button", { name: "Retry" }).click();
  await expect(rows).toHaveCount(2);
  await expect(earlier).toHaveCount(0);
  await page.getByRole("combobox", { name: "Activity filter" }).click();
  await page.getByRole("option", { name: "Needs attention" }).click();
  await expect(rows).toHaveCount(0);
});

test("an event opens its own catalog item, not the series it belongs to", async ({ page }) => {
  const entry = catalogEntry("Nested item", "entry/été?part=1");
  entry.ancestors = [{ key: "show", title: "Parent title" }];
  await mockApi(page, {
    ...timeline(activity({ itemKey: entry.item.key }), null),
    "GET /connections": [connection()],
    "GET /sources/*/items": ({ query }) => {
      const filter = JSON.parse(query.get("filter") ?? "null");
      const exact = query.get("descendants") === "true" && filter?.filters[0].values[0] === entry.item.key;
      return catalogPage([exact ? entry : catalogEntry("Parent title", "show", true)]);
    },
    [`GET /sources/*/items/${utf8Hex(entry.item.key)}`]: entry.item,
  });
  await page.goto("/activity");
  await page.getByRole("button", { name: "View activity: First light" }).click();
  await page.getByRole("link", { name: "Open item in catalog" }).click();
  await expect(inspector(page, "Nested item").getByRole("heading", { name: "Nested item" })).toBeInViewport();
  await expect(page.getByRole("button", { name: "Inspect Nested item" })).toHaveAttribute("aria-pressed", "true");
});

test("a play keeps the service's date and links its reference to the exact mapping search", async ({ page }) => {
  const reference = "example.library://item/1 + 2&3";
  await mockApi(
    page,
    timeline(activity({ kind: "event", summary: "Completed" }), {
      kind: "event",
      data: { kind: "completed", references: [reference], time: { kind: "date", value: "2029-12-31" } },
    }),
  );
  await page.goto("/activity");
  await page.getByRole("button", { name: "View activity: First light" }).click();
  const drawer = page.getByRole("dialog", { name: "Activity details" });
  await expect(drawer.locator("time")).toHaveText("2029-12-31");
  const link = drawer.getByRole("link", { name: reference });
  const url = new URL((await link.getAttribute("href"))!, page.url());
  expect(url.pathname).toBe("/mappings");
  expect(url.searchParams.get("endpoint")).toBe(reference);
});

test("an old request for review shows that its run has completed since", async ({ page }) => {
  await mockApi(page, {
    ...timeline(activity({ kind: "run", status: "awaiting_review", runId, title: "Library merge" }), {
      kind: "run",
      data: { status: "completed", trigger: "manual", writes: { skipped: 1 }, findings: [], findingCount: 0 },
    }),
    "GET /sync/runs/*": runDetail({ run: { status: "completed" } }),
  });
  await page.goto("/activity");
  await page.getByRole("button", { name: "View activity: Library merge" }).click();
  await expect(page.getByRole("region", { name: "Current run" })).toContainText("Completed");
  await page.getByRole("link", { name: "View synchronization run" }).click();
  const run = page.getByRole("dialog", { name: "Library merge" });
  await expect(run).toBeVisible();
  await run.getByRole("button", { name: "Close run" }).click();
  await expect(page).not.toHaveURL(/\?run=/);
});
