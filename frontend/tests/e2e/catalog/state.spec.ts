import { utf8Hex } from "#/lib/api/scalars.ts";
import { expect, inspector, test } from "#tests/support/app.ts";
import { catalogEntry, catalogPage } from "#tests/support/catalog.ts";
import {
  apiError,
  connection,
  connectionId,
  fallback,
  json,
  mockApi,
  runId,
  source,
  sourceId,
} from "#tests/support/legacy.ts";

test("state stays readable during a lock failure and a pending review keeps its run link", async ({ page }) => {
  const entry = catalogEntry("Northstar", "movie/1");
  const rating = { kind: "rating" } as const;
  entry.item.state = { tracked: true, fields: [{ field: rating, value: { kind: "rating", value: "7.5" } }] };
  const base = `/api/v1/sources/${sourceId}`;
  const item = `${base}/items/${utf8Hex(entry.item.key)}`;
  let locksUnavailable = true;
  await mockApi(page, async (route) => {
    const { pathname } = new URL(route.request().url());
    if (pathname === "/api/v1/connections") return json(route, [{ ...connection, sources: [source] }]);
    if (pathname === `${base}/items`) return json(route, catalogPage([entry]));
    if (pathname === item) return json(route, entry.item);
    if (pathname === `${item}/events`) return json(route, { events: [] });
    if (pathname === `${base}/profile`)
      return json(route, {
        maximumWrites: 1,
        capabilityProfiles: [
          {
            id: entry.item.capabilityProfile,
            fields: [{ field: rating, writable: true, clearable: false }],
            removable: false,
            creatable: false,
            appendHistory: false,
          },
        ],
      });
    if (pathname === `${item}/locks` && locksUnavailable) {
      locksUnavailable = false;
      return apiError(route, 503, "unavailable", "Locks unavailable");
    }
    if (pathname === `${item}/edits`) {
      expect(route.request().postDataJSON().fields).toEqual([
        { field: rating, value: { kind: "rating", value: "8.5" } },
      ]);
      return json(route, { run: { id: runId, status: "awaiting_review" }, writes: [] });
    }
    return fallback(route);
  });
  await page.goto(`/catalog?connection=${connectionId}&source=${sourceId}`);
  await page.getByRole("button", { name: "Inspect Northstar" }).click();
  const panel = inspector(page, "Northstar");
  await panel.getByRole("tab", { name: "State & history" }).click();
  const edit = panel.getByRole("button", { name: "Edit Rating" });
  await expect(panel.getByRole("alert")).toContainText("Locks unavailable");
  await expect(panel.getByRole("region", { name: "Current state" }).getByText("7.5", { exact: true })).toBeVisible();
  await expect(edit).toHaveCount(0);
  await panel.getByRole("button", { name: "Retry" }).click();
  await edit.click();
  await panel.getByRole("textbox", { name: "Rating" }).fill("8.50");
  await panel.getByRole("button", { name: "Save edit" }).click();
  await expect(panel.getByRole("alert")).toHaveText("The destination changed. Review your edit in Synchronization.");
  await expect(panel.getByRole("link", { name: "View submitted run" })).toHaveAttribute(
    "href",
    `/synchronization?run=${runId}`,
  );
  await expect(panel.getByRole("region", { name: "Current state" }).getByText("7.5", { exact: true })).toBeVisible();
});
