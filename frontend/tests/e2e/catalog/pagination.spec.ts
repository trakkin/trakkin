import { connection, connectionId, fallback, json, mockApi, source, sourceId } from "$tests/support/api";
import { expect, test } from "$tests/support/app";
import { catalogEntry } from "$tests/support/catalog";

const path = `/api/v1/sources/${sourceId}/items`;

test("turning pages follows cursors and keeps the inspected item open", async ({ page }) => {
  await mockApi(page, async (route) => {
    const url = new URL(route.request().url());
    if (url.pathname === "/api/v1/connections") return json(route, [{ ...connection, sources: [source] }]);
    if (url.pathname === path) {
      const start = Number(url.searchParams.get("cursor")?.replace("cursor-", "") ?? 0);
      return json(route, {
        entries: Array.from({ length: 60 }, (_, i) => catalogEntry(`Title ${start + i}`, String(start + i))),
        nextCursor: start < 120 ? `cursor-${start + 60}` : null,
      });
    }
    if (url.pathname.startsWith(`${path}/`)) {
      const key = Buffer.from(url.pathname.split("/").at(-1)!, "hex").toString();
      return json(route, catalogEntry(`Title ${key}`, key).item);
    }
    return fallback(route);
  });
  await page.goto(`/catalog?connection=${connectionId}&source=${sourceId}`);
  const entries = page.getByRole("list", { name: "Catalog entries" }).getByRole("listitem");
  const pages = page.getByRole("navigation", { name: "Catalog pages" });
  const next = pages.getByRole("button", { name: "Next page" });
  const previous = pages.getByRole("button", { name: "Previous page" });
  await expect(previous).toBeDisabled();
  await next.click();
  await expect(pages).toContainText("Page 2");
  await page.getByRole("button", { name: "Inspect Title 60", exact: true }).click();
  const detail = page.getByRole("region", { name: "Catalog details for Title 60" });
  await expect(detail).toBeVisible();
  await next.click();
  await expect(entries.first()).toContainText("Title 120");
  await expect(next).toBeDisabled();
  await expect(detail).toBeVisible();
  await previous.click();
  await expect(page.getByRole("button", { name: "Inspect Title 60", exact: true })).toHaveAttribute(
    "aria-pressed",
    "true",
  );
  await previous.click();
  await expect(entries.first()).toContainText("Title 0");
  await expect(previous).toBeDisabled();
});

test("a delayed page cannot replace a new search", async ({ page }) => {
  const release = Promise.withResolvers<void>();
  const finished = Promise.withResolvers<void>();
  await mockApi(page, async (route) => {
    const url = new URL(route.request().url());
    if (url.pathname === "/api/v1/connections") return json(route, [{ ...connection, sources: [source] }]);
    if (url.pathname !== path) return fallback(route);
    if (url.searchParams.get("search") === "sunrise") {
      expect(url.searchParams.has("cursor")).toBe(false);
      return json(route, { entries: [catalogEntry("Sunrise", "1")], nextCursor: null });
    }
    if (!url.searchParams.has("cursor"))
      return json(route, { entries: [catalogEntry("First light", "0")], nextCursor: "more" });
    await release.promise;
    try {
      return await json(route, { entries: [catalogEntry("Old results", "2")], nextCursor: "stale" });
    } finally {
      finished.resolve();
    }
  });
  await page.goto(`/catalog?connection=${connectionId}&source=${sourceId}`);
  const pager = page.getByRole("navigation", { name: "Catalog pages" });
  await pager.getByRole("button", { name: "Next page" }).click();
  const search = page.getByRole("combobox", { name: "Search catalog" });
  await search.fill("sunrise");
  await search.press("Enter");
  const result = page.getByRole("button", { name: "Inspect Sunrise" });
  await expect(result).toBeVisible();
  release.resolve();
  await finished.promise;
  await expect(result).toBeVisible();
  await expect(pager).toHaveCount(0);
});
