import { connection, connectionId, fallback, json, mockApi, source, sourceId } from "#tests/support/api.ts";
import { expect, test, type Page } from "#tests/support/app.ts";
import { catalogEntry } from "#tests/support/catalog.ts";

const path = `/api/v1/sources/${sourceId}/items`;

async function openCatalog(page: Page) {
  const requests: { start: number; limit: number }[] = [];
  await mockApi(page, async (route) => {
    const url = new URL(route.request().url());
    if (url.pathname === "/api/v1/connections") return json(route, [{ ...connection, sources: [source] }]);
    if (url.pathname === path) {
      const limit = Number(url.searchParams.get("limit"));
      const start = Number(url.searchParams.get("cursor")?.replace("cursor-", "") ?? 0);
      expect(limit).toBeGreaterThan(0);
      expect(limit).toBeLessThanOrEqual(100);
      requests.push({ start, limit });
      const entries = Array.from({ length: limit }, (_, i) => {
        const entry = catalogEntry(`Title ${start + i}`, String(start + i));
        if (url.searchParams.has("descendants")) entry.ancestors = [{ key: "collection", title: "Collection" }];
        return entry;
      });
      return json(route, { entries, nextCursor: `cursor-${start + limit}` });
    }
    if (url.pathname.startsWith(`${path}/`)) {
      const key = Buffer.from(url.pathname.split("/").at(-1)!, "hex").toString();
      return json(route, catalogEntry(`Title ${key}`, key).item);
    }
    return fallback(route);
  });
  await page.goto(`/catalog?connection=${connectionId}&source=${sourceId}`);
  const entries = page.getByRole("list", { name: "Catalog entries" });
  const pages = page.getByRole("navigation", { name: "Catalog pages" });
  await expect(pages).toBeInViewport();
  const next = pages.getByRole("button", { name: "Next page" });
  const previous = pages.getByRole("button", { name: "Previous page" });
  async function checkPage() {
    await expect(next).toBeEnabled();
    const dimensions = await entries.evaluate((list) => {
      const boxes = Array.from(list.children, (item) => item.getBoundingClientRect());
      const columns = boxes.filter(({ y }) => y === boxes[0].y).length;
      const bottom = boxes.at(-1)!.bottom;
      const visible = list.closest(".overflow-y-auto")!.getBoundingClientRect();
      return {
        columns,
        count: boxes.length,
        remaining: visible.bottom - bottom,
        firstVisible: boxes[0].top >= visible.top,
      };
    });
    expect(dimensions.firstVisible).toBe(true);
    expect(dimensions.remaining).toBeGreaterThanOrEqual(0);
    expect(dimensions.remaining).toBeLessThan(25);
    expect(dimensions.count % dimensions.columns).toBe(0);
    expect(dimensions.count).toEqual(requests.at(-1)!.limit);
    await expect(pages).toBeInViewport({ ratio: 1 });
    return dimensions;
  }
  return { entries, pages, next, previous, requests, checkPage };
}

test("catalog page size fits complete rows and tracks the layout and viewport", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 960 });
  const { requests, checkPage } = await openCatalog(page);
  const grid = await checkPage();
  expect(grid.columns).toBeGreaterThan(1);
  expect(grid.count).toBeGreaterThan(grid.columns);
  expect(requests).toEqual([{ start: 0, limit: grid.count }]);
  await page.setViewportSize({ width: 390, height: 844 });
  await expect.poll(() => requests.at(-1)!.limit).toBeLessThan(grid.count);
  const phone = await checkPage();
  expect(phone.columns).toBeLessThan(grid.columns);
  await page.getByRole("tab", { name: "List view" }).click();
  await expect.poll(() => requests.at(-1)!.limit).toBeGreaterThan(phone.count);
  const list = await checkPage();
  expect(list.columns).toBe(1);
  await page.getByRole("switch", { name: "Flatten" }).click();
  await expect.poll(() => requests.at(-1)!.limit).toBeLessThan(list.count);
  await checkPage();
});

test("a delayed resize cannot replace a new search or its short final page", async ({ page }) => {
  const sizing = Promise.withResolvers<void>();
  const release = Promise.withResolvers<void>();
  const finished = Promise.withResolvers<void>();
  let initialLimit = 0;
  let resizedLimit = 0;
  await mockApi(page, async (route) => {
    const url = new URL(route.request().url());
    if (url.pathname === "/api/v1/connections") return json(route, [{ ...connection, sources: [source] }]);
    if (url.pathname !== path) return fallback(route);
    const limit = Number(url.searchParams.get("limit"));
    if (url.searchParams.get("search") === "sunrise") {
      expect(url.searchParams.has("cursor")).toBe(false);
      expect(limit).toEqual(resizedLimit);
      return json(route, { entries: [catalogEntry("Sunrise", "1")], nextCursor: null });
    }
    if (!initialLimit) {
      initialLimit = limit;
      return json(route, {
        entries: Array.from({ length: limit }, (_, i) => catalogEntry(`Title ${i}`, String(i))),
        nextCursor: "more",
      });
    }
    resizedLimit = limit;
    sizing.resolve();
    await release.promise;
    try {
      return await json(route, { entries: [catalogEntry("Old results", "2")], nextCursor: "stale" });
    } finally {
      finished.resolve();
    }
  });
  await page.setViewportSize({ width: 1440, height: 960 });
  await page.goto(`/catalog?connection=${connectionId}&source=${sourceId}`);
  const pager = page.getByRole("navigation", { name: "Catalog pages" });
  await expect(pager).toBeVisible();
  await page.setViewportSize({ width: 390, height: 844 });
  await sizing.promise;
  expect(resizedLimit).toBeLessThan(initialLimit);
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

test("resizing and inspecting on later pages preserves the item and contiguous cursor navigation", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 960 });
  const { entries, pages, next, previous, requests, checkPage } = await openCatalog(page);
  const first = await checkPage();
  await next.click();
  await expect(pages).toContainText("Page 2");
  expect(requests.at(-1)).toEqual({ start: first.count, limit: first.count });
  const title = `Title ${2 * first.count - 1}`;
  const selected = entries.getByRole("button", { name: `Inspect ${title}`, exact: true });
  await selected.click();
  const detail = page.getByRole("region", { name: `Catalog details for ${title}` });
  await expect(detail).toBeVisible();
  await expect.poll(() => requests.at(-1)!.limit).toBeLessThan(first.count);
  const split = await checkPage();
  await expect(selected).toBeInViewport();
  const start = Math.floor((2 * first.count - 1) / split.count) * split.count;
  await expect(entries.getByRole("listitem").first()).toContainText(`Title ${start}`);
  await next.click();
  await expect(entries.getByRole("listitem").first()).toContainText(`Title ${start + split.count}`);
  await previous.click();
  await expect(selected).toHaveAttribute("aria-pressed", "true");
  await detail.getByRole("button", { name: "Close catalog details" }).click();
  await expect(entries.getByRole("listitem")).toHaveCount(first.count);
  await expect(pages).toContainText("Page 2");
  await previous.click();
  await expect(pages).toContainText("Page 1");
  await expect(entries.getByRole("listitem").first()).toContainText("Title 0");
  await expect(previous).toBeDisabled();
});
