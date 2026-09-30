import { utf8Hex } from "$/lib/api/scalars";
import { connection, fallback, json, mockApi, refreshScan, source, sourceId } from "$tests/support/api";
import { expect, test } from "$tests/support/app";
import { catalogEntry, catalogPage, rootCatalog } from "$tests/support/catalog";

test("catalog list navigation preserves the selected row and keyboard focus on the way back", async ({ page }) => {
  const entry = catalogEntry("Northstar", "movie/1");
  const items = `/api/v1/sources/${sourceId}/items`;
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/connections") return json(route, [{ ...connection, sources: [source] }]);
    if (path === items) return json(route, catalogPage([entry]));
    if (path === `${items}/${utf8Hex(entry.item.key)}`) return json(route, entry.item);
    return fallback(route);
  });
  await page.goto("/catalog");
  const account = page.getByRole("button", { name: /^Open connection/ });
  const library = page.getByRole("button", { name: /^Open source/ });
  await account.press("Enter");
  await expect(library).toBeFocused();
  await library.press("Enter");
  const row = page.getByRole("button", { name: "Inspect Northstar" });
  await row.press("Enter");
  await expect(row).toHaveAttribute("aria-pressed", "true");
  await row.press("Escape");
  await expect(row).toHaveAttribute("aria-pressed", "false");
  await expect(row).toBeFocused();
  const back = page.getByRole("button", { name: "Back one catalog level" });
  await back.click();
  await expect(library).toBeFocused();
  await back.click();
  await expect(account).toBeFocused();
});

test("browses sparse hierarchy, inspects an item, and refreshes through scans", async ({ page }) => {
  const prefix = `/api/v1/sources/${sourceId}`;
  const episode = catalogEntry("Third episode", "episode/3");
  episode.item.metadata.summary = {
    label: "Description",
    values: [{ kind: "text", value: "Episode two is missing." }],
  };
  episode.item.state = {
    tracked: true,
    fields: [{ field: { kind: "completed" }, value: { kind: "flag", value: true } }],
  };
  let scans = 0;
  let episodePages = 0;
  await mockApi(page, async (route) => {
    const url = new URL(route.request().url());
    if (url.pathname === "/api/v1/connections") return json(route, [{ ...connection, sources: [source] }]);
    if (url.pathname === `${prefix}/items`) {
      if (!url.searchParams.has("parent")) return json(route, rootCatalog());
      episodePages++;
      return json(route, catalogPage([episode]));
    }
    if (url.pathname === `${prefix}/items/${utf8Hex(episode.item.key)}`) return json(route, episode.item);
    if (url.pathname === `${prefix}/scans`) {
      scans += 1;
      return json(route, refreshScan("queued"));
    }
    if (url.pathname === `${prefix}/scans/latest`) return json(route, refreshScan("complete"));
    return fallback(route);
  });
  await page.goto("/catalog");
  await page.getByRole("button", { name: /^Open connection/ }).click();
  await page.getByRole("button", { name: /^Open source/ }).click();
  await page.getByRole("button", { name: "Browse Northstar" }).click();
  await page.getByRole("button", { name: "Inspect Third episode" }).click();
  await expect(page.getByText("Episode two is missing.")).toBeVisible();
  await page.getByRole("tab", { name: "State" }).click();
  await expect(page.getByRole("region", { name: "Current state" }).getByText("Yes")).toBeVisible();
  expect(episodePages).toBe(1);
  await page.getByRole("button", { name: "Scan Fixture Catalog", exact: true }).click();
  await expect.poll(() => [scans, episodePages]).toEqual([1, 2]);
  await expect(page.getByText("Scanned", { exact: true })).toBeVisible();
});
