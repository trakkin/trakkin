import { mockApi } from "#tests/support/api.ts";
import { expect, inspector, test, type Page } from "#tests/support/app.ts";
import { catalogEntry, catalogPage, libraryPage } from "#tests/support/catalog.ts";
import { connection } from "#tests/support/connections.ts";

const desktop = { width: 1440, height: 960 };
const phone = { width: 390, height: 844 };

async function openCatalog(page: Page) {
  const requests: { start: number; limit: number }[] = [];
  await mockApi(page, {
    "GET /connections": [connection()],
    "GET /libraries/*/items": ({ query }) => {
      const limit = Number(query.get("limit"));
      const start = Number(query.get("cursor")?.replace("cursor-", "") ?? 0);
      requests.push({ start, limit });
      const entries = Array.from({ length: limit }, (_, index) => {
        const entry = catalogEntry(`Title ${start + index}`, String(start + index));
        if (query.has("descendants")) entry.ancestors = [{ key: "collection", title: "Collection" }];
        return entry;
      });
      return { entries, nextCursor: `cursor-${start + limit}` };
    },
    "GET /libraries/*/items/*": ({ params }) => {
      const key = Buffer.from(params[1], "hex").toString();
      return catalogEntry(`Title ${key}`, key).item;
    },
  });
  await page.setViewportSize(desktop);
  await page.goto(libraryPage);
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

test("a catalog page fills the screen with complete rows in every layout", { tag: "@firefox" }, async ({ page }) => {
  const { requests, checkPage } = await openCatalog(page);
  const grid = await checkPage();
  expect(grid.columns).toBeGreaterThan(1);
  expect(requests).toEqual([{ start: 0, limit: grid.count }]);
  await page.setViewportSize(phone);
  await expect.poll(() => requests.at(-1)!.limit).toBeLessThan(grid.count);
  const small = await checkPage();
  expect(small.columns).toBeLessThan(grid.columns);
  await page.getByRole("tab", { name: "List view" }).click();
  await expect.poll(() => requests.at(-1)!.limit).toBeGreaterThan(small.count);
  const list = await checkPage();
  expect(list.columns).toBe(1);
  await page.getByRole("switch", { name: "Show all levels" }).click();
  await expect.poll(() => requests.at(-1)!.limit).toBeLessThan(list.count);
  await checkPage();
});

test("a page resized too late can't replace a newer search", async ({ page }) => {
  const resizing = Promise.withResolvers<void>();
  const released = Promise.withResolvers<void>();
  let initial = 0;
  await mockApi(page, {
    "GET /connections": [connection()],
    "GET /libraries/*/items": async ({ query }) => {
      if (query.get("search") === "sunrise") {
        expect(query.has("cursor")).toBe(false);
        return catalogPage([catalogEntry("Sunrise", "1")]);
      }
      const limit = Number(query.get("limit"));
      if (!initial) {
        initial = limit;
        return { entries: [catalogEntry("Old results", "2")], nextCursor: "more" };
      }
      expect(limit).toBeLessThan(initial);
      resizing.resolve();
      await released.promise;
      return { entries: [catalogEntry("Late results", "3")], nextCursor: "stale" };
    },
  });
  await page.setViewportSize(desktop);
  await page.goto(libraryPage);
  const pages = page.getByRole("navigation", { name: "Catalog pages" });
  await expect(pages).toBeVisible();
  const aborted = page.waitForEvent("requestfailed", (request) => request.url().includes("/items?"));
  await page.setViewportSize(phone);
  await resizing.promise;
  const search = page.getByRole("combobox", { name: "Search catalog" });
  await search.fill("sunrise");
  await search.press("Enter");
  await aborted;
  released.resolve();
  await expect(page.getByRole("button", { name: "Inspect Sunrise" })).toBeVisible();
  await expect(pages).toHaveCount(0);
});

test("the selected item stays in view when its details make the page smaller", async ({ page }) => {
  const { entries, pages, next, previous, requests, checkPage } = await openCatalog(page);
  const first = await checkPage();
  await next.click();
  await expect(pages).toContainText("Page 2");
  expect(requests.at(-1)).toEqual({ start: first.count, limit: first.count });
  const title = `Title ${2 * first.count - 1}`;
  const selected = entries.getByRole("button", { name: `Inspect ${title}`, exact: true });
  await selected.click();
  const detail = inspector(page, title);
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
  await detail.getByRole("button", { name: "Close details" }).click();
  await expect(entries.getByRole("listitem")).toHaveCount(first.count);
  await expect(pages).toContainText("Page 2");
  await previous.click();
  await expect(pages).toContainText("Page 1");
  await expect(entries.getByRole("listitem").first()).toContainText("Title 0");
  await expect(previous).toBeDisabled();
});
