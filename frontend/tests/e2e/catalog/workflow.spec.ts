import { utf8Hex } from "#/lib/api/scalars.ts";
import { claim, fingerprint, original } from "#tests/e2e/mappings/fixtures.ts";
import {
  connection,
  connectionId,
  fallback,
  json,
  mockApi,
  refreshScan,
  source,
  sourceId,
} from "#tests/support/api.ts";
import { expect, test } from "#tests/support/app.ts";
import { catalogEntry, catalogPage, rootCatalog } from "#tests/support/catalog.ts";

test("the catalog uses the integration icon only for the connection", async ({ page }) => {
  const asset = (name: string) => ({
    key: { namespace: "fixture", value: name },
    kind: { namespace: "dev.trakkin.artwork", name },
    href: `/api/v1/artwork/${name}`,
  });
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/connections")
      return json(route, [
        {
          ...connection,
          sources: [
            {
              ...source,
              artwork: [asset("poster")],
              connectionArtwork: [asset("poster"), asset("logo"), asset("icon")],
            },
          ],
        },
      ]);
    if (path === `/api/v1/sources/${sourceId}/items`) return json(route, rootCatalog());
    if (path === "/api/v1/artwork/icon")
      return route.fulfill({
        contentType: "image/svg+xml",
        body: '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><circle r="8" cx="10" cy="10"/></svg>',
      });
    return fallback(route);
  });
  await page.goto("/integrations/connections");
  const icon = page.getByRole("listitem", { name: connection.displayName }).locator("img");
  await expect(icon).toHaveAttribute("src", /artwork\/icon$/);
  const src = await icon.getAttribute("src");
  await page.goto("/catalog");
  const account = page.getByRole("button", { name: /^Open connection/ });
  const image = account.locator("img");
  await expect(image).toHaveAttribute("src", src!);
  await account.click();
  const library = page.getByRole("button", { name: /^Open source/ });
  await expect(library.locator("img")).toHaveCount(0);
  await library.click();
  const entry = page.getByRole("button", { name: "Inspect Northstar" });
  await expect(entry).toBeVisible();
});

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
  await page.getByRole("tab", { name: "List view" }).click();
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

test("mapping pages load on demand, deduplicate claims, and reject mixed revisions", async ({ page }) => {
  const entry = catalogEntry("Northstar", "movie/1");
  entry.item.alternates.push({ kind: "reference", reference: "other.example://42" });
  const items = `/api/v1/sources/${sourceId}/items`;
  const requests: URLSearchParams[] = [];
  await mockApi(page, async (route) => {
    const { pathname, searchParams } = new URL(route.request().url());
    if (pathname === "/api/v1/connections") return json(route, [{ ...connection, sources: [source] }]);
    if (pathname === items) return json(route, catalogPage([entry]));
    if (pathname === `${items}/${utf8Hex(entry.item.key)}`) return json(route, entry.item);
    if (pathname === `${items}/${utf8Hex(entry.item.key)}/identifiers`)
      return json(route, {
        own: [{ address: "dev.trakkin.fixture://movie/1", root: "dev.trakkin.fixture://movie/1", mapped: true }],
        alternates: [{ address: "other.example://42", root: "other.example://42", mapped: false }],
      });
    if (pathname === "/api/v1/mappings" && searchParams.has("endpoint")) {
      requests.push(searchParams);
      if (searchParams.has("cursor"))
        return json(route, { fingerprint: "b".repeat(64), items: [claim("two", "New rule")] });
      return json(route, {
        fingerprint,
        items: [claim("one", original)],
        nextCursor: searchParams.get("endpoint") === "other.example://42" ? "next" : null,
      });
    }
    return fallback(route);
  });
  await page.goto(`/catalog?connection=${connectionId}&source=${sourceId}`);
  await page.getByRole("button", { name: "Inspect Northstar" }).click();
  const panel = page.getByRole("region", { name: "Catalog details for Northstar" });
  await expect(panel.getByText("movie/1")).toBeVisible();
  expect(requests).toHaveLength(0);
  await panel.getByRole("tab", { name: "Mappings" }).click();
  await expect(panel.getByText(original, { exact: true })).toBeVisible();
  expect(requests).toHaveLength(2);
  await panel.getByRole("tab", { name: "Overview" }).click();
  await panel.getByRole("tab", { name: "Mappings" }).click();
  await panel.getByRole("button", { name: "More mappings" }).click();
  await expect(panel.getByRole("alert")).toContainText("Mappings changed while this page was loading.");
  expect(requests).toHaveLength(3);
  expect(requests[2].get("expectedFingerprint")).toBe(fingerprint);
  await expect(panel.getByText("New rule")).toHaveCount(0);
  await panel.getByRole("button", { name: "Retry mappings" }).click();
  await expect(panel.getByRole("button", { name: "More mappings" })).toBeVisible();
  expect(requests).toHaveLength(5);
});

test("match order saves the library's preferred and ignored namespaces", async ({ page }) => {
  const entry = catalogEntry("Northstar", "movie/1");
  const items = `/api/v1/sources/${sourceId}/items`;
  const saved: unknown[] = [];
  const namespaces = [
    { namespace: "com.imdb", items: 3 },
    { namespace: "org.themoviedb", items: 5 },
  ];
  await mockApi(page, async (route) => {
    const request = route.request();
    const { pathname } = new URL(request.url());
    if (pathname === "/api/v1/connections") return json(route, [{ ...connection, sources: [source] }]);
    if (pathname === items) return json(route, catalogPage([entry]));
    if (pathname === `${items}/${utf8Hex(entry.item.key)}`) return json(route, entry.item);
    if (pathname === `${items}/${utf8Hex(entry.item.key)}/identifiers`) return json(route, { own: [], alternates: [] });
    if (pathname === `/api/v1/sources/${sourceId}/identifiers`) {
      if (request.method() !== "PUT") return json(route, { preferred: [], ignored: [], namespaces });
      saved.push(request.postDataJSON());
      return json(route, { ...request.postDataJSON(), namespaces });
    }
    return fallback(route);
  });
  await page.goto(`/catalog?connection=${connectionId}&source=${sourceId}`);
  await page.getByRole("button", { name: "Inspect Northstar" }).click();
  const panel = page.getByRole("region", { name: "Catalog details for Northstar" });
  await panel.getByRole("tab", { name: "Mappings" }).click();
  await panel.getByRole("button", { name: "Match order" }).click();
  const dialog = page.getByRole("dialog", { name: "Match order" });
  await dialog.getByRole("button", { name: "Prefer org.themoviedb" }).click();
  await expect(dialog.getByRole("region", { name: "Preferred namespaces" })).toContainText("org.themoviedb");
  await dialog.getByRole("switch", { name: "Match through com.imdb" }).click();
  await expect(dialog.getByRole("button", { name: "Prefer com.imdb" })).toBeDisabled();
  await dialog.getByRole("button", { name: "Save" }).click();
  await expect(dialog).toBeHidden();
  expect(saved).toEqual([{ preferred: ["org.themoviedb"], ignored: ["com.imdb"] }]);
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
    if (url.pathname === `${prefix}/items/${utf8Hex(episode.item.key)}/events`) {
      const earlier = url.searchParams.has("before");
      return json(route, {
        events: [
          {
            id: earlier ? "earlier" : "latest",
            event: {
              kind: earlier ? "started" : "completed",
              time: { kind: "date", value: earlier ? "2026-04-04" : "2026-04-05" },
              item: episode.item.key,
              references: [],
            },
          },
        ],
        nextCursor: earlier ? null : "00000000-0000-0000-0000-000000000001",
      });
    }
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
  const history = page.getByRole("region", { name: "Activity history" });
  await expect(history.getByText("2026-04-05")).toBeVisible();
  await history.getByRole("button", { name: "Load earlier activity" }).click();
  await expect(history.getByText("2026-04-04")).toBeVisible();
  expect(episodePages).toBe(1);
  await page.getByRole("button", { name: "Scan Fixture Catalog", exact: true }).click();
  await expect.poll(() => [scans, episodePages]).toEqual([1, 2]);
  await expect(page.getByText("Scanned", { exact: true })).toBeVisible();
});
