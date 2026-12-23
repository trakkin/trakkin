import { connection, fallback, json, mockApi, source, sourceId } from "#tests/support/api.ts";
import { blockLocalStorage, expect, test, type Page } from "#tests/support/app.ts";
import { rootCatalog } from "#tests/support/catalog.ts";

async function openCatalog(page: Page) {
  await mockApi(page, async (route) => {
    const url = new URL(route.request().url());
    if (url.pathname === "/api/v1/connections") return json(route, [{ ...connection, sources: [source] }]);
    if (url.pathname === `/api/v1/sources/${sourceId}/items`) return json(route, rootCatalog());
    return fallback(route);
  });
  await page.goto("/catalog");
  await page.getByRole("list", { name: "Catalog connections", exact: true }).getByRole("button").first().click();
  await page.getByRole("list", { name: "Catalog sources", exact: true }).getByRole("button").first().click();
}

test("switching the catalog view updates other tabs and survives a reload", async ({ page, context }) => {
  const other = await context.newPage();
  await openCatalog(page);
  await openCatalog(other);
  await page.getByRole("tab", { name: "List view" }).click();
  await expect(other.getByRole("tab", { name: "List view" })).toHaveAttribute("aria-selected", "true");
  await page.reload();
  await expect(page.getByRole("tab", { name: "List view" })).toHaveAttribute("aria-selected", "true");
});

test("disabled storage does not prevent using the catalog", async ({ page }) => {
  await blockLocalStorage(page);
  await openCatalog(page);
  await page.getByRole("tab", { name: "List view" }).click();
  await expect(page.getByRole("tab", { name: "List view" })).toHaveAttribute("aria-selected", "true");
});
