import { utf8Hex } from "#/lib/api/scalars.ts";
import { claim, fingerprint, mappingPage, original } from "#tests/e2e/mappings/fixtures.ts";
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
import { expect, inspector, test } from "#tests/support/app.ts";
import { catalogEntry, catalogPage, rootCatalog } from "#tests/support/catalog.ts";

const picture = {
  contentType: "image/svg+xml",
  body: '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><circle r="8" cx="10" cy="10"/></svg>',
};

test("connections fall back to the provider's icon and libraries show their own", async ({ page }) => {
  const own = "/api/v1/connections/own/icon";
  const provider = "/api/v1/providers/fixture/icon";
  const library = "/api/v1/sources/library/icon";
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/connections")
      return json(route, [
        {
          ...connection,
          displayName: "Own",
          icon: own,
          providerIcon: provider,
          sources: [
            { ...source, displayName: "Films", icon: library },
            { ...source, id: "plain", displayName: "Shows" },
          ],
        },
        { ...connection, id: "inherited", displayName: "Inherited", icon: null, providerIcon: provider, sources: [] },
        { ...connection, id: "plain", displayName: "Plain", icon: null, providerIcon: null, sources: [] },
      ]);
    if ([own, provider, library].includes(path)) return route.fulfill(picture);
    return fallback(route);
  });
  await page.goto("/integrations/connections");
  const icon = (name: string) => page.getByRole("listitem", { name, exact: true }).locator("img");
  await expect(icon("Own")).toHaveAttribute("src", own);
  await expect(icon("Inherited")).toHaveAttribute("src", provider);
  await expect(icon("Plain")).toHaveCount(0);
  await expect(page.getByRole("listitem", { name: "Plain" }).locator("svg.lucide-server")).toBeVisible();
  await page.goto("/catalog");
  const account = page.getByRole("button", { name: "Open connection Own" });
  await expect(account.locator("img")).toHaveAttribute("src", own);
  await account.click();
  await expect(page.getByRole("button", { name: "Open source Films" }).locator("img")).toHaveAttribute("src", library);
  const shows = page.getByRole("button", { name: "Open source Shows" });
  await expect(shows.locator("img")).toHaveCount(0);
  await expect(shows.locator("svg.lucide-folder")).toBeVisible();
});

test("items show the best picture that loads for each view and end in an icon", async ({ page }) => {
  const artwork = {
    portrait: "/api/v1/sources/library/items/61/artwork/portrait",
    landscape: "/api/v1/sources/library/items/61/artwork/landscape",
    square: "/api/v1/sources/library/items/61/artwork/square",
  };
  const missing = "/api/v1/sources/library/items/62/artwork/portrait";
  const items = [
    catalogEntry("Complete", "a", false, artwork),
    catalogEntry("Broken", "b", false, { ...artwork, portrait: missing }),
    catalogEntry("Bare", "c"),
    catalogEntry("Bare collection", "d", true),
  ];
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/connections")
      return json(route, [{ ...connection, icon: null, providerIcon: null, sources: [source] }]);
    if (path === `/api/v1/sources/${sourceId}/items`) return json(route, catalogPage(items));
    if (Object.values(artwork).includes(path)) return route.fulfill(picture);
    return fallback(route);
  });
  await page.goto(`/catalog?connection=${connectionId}&source=${sourceId}`);
  const entry = (name: string) => page.getByRole("button", { name: `Inspect ${name}`, exact: true });
  await expect(entry("Complete").locator("img")).toHaveAttribute("src", artwork.portrait);
  await expect(entry("Broken").locator("img")).toHaveAttribute("src", artwork.square);
  await expect(entry("Broken").locator("img")).toHaveClass(/object-scale-down/);
  await expect(entry("Bare").locator("svg.lucide-file")).toBeVisible();
  await expect(entry("Bare collection").locator("svg.lucide-folder")).toBeVisible();
  await page.getByRole("tab", { name: "List view" }).click();
  await expect(entry("Complete").locator("img")).toHaveAttribute("src", artwork.square);
  await expect(entry("Bare").locator("svg.lucide-file")).toBeVisible();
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
  const back = page.getByRole("button", { name: "Back one level" });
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
      if (searchParams.has("cursor")) return json(route, mappingPage([claim("two", "New rule")], "b".repeat(64)));
      return json(route, {
        ...mappingPage([claim("one", original)]),
        nextCursor: searchParams.get("endpoint") === "other.example://42" ? "next" : null,
      });
    }
    return fallback(route);
  });
  await page.goto(`/catalog?connection=${connectionId}&source=${sourceId}`);
  await page.getByRole("button", { name: "Inspect Northstar" }).click();
  const panel = inspector(page, "Northstar");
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
  await expect(panel.getByRole("link", { name: "New mapping" })).toHaveAttribute(
    "href",
    "/mappings?endpoint=dev.trakkin.fixture%3A%2F%2Fmovie%2F1&catalog=false&create=1",
  );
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
  const panel = inspector(page, "Northstar");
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
  episode.item.metadata.url = {
    label: "Source",
    values: [
      { kind: "text", value: "https://catalog.example/episode/3" },
      { kind: "text", value: "javascript:alert(1)" },
    ],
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
  const link = page.getByRole("link", { name: "https://catalog.example/episode/3" });
  await expect(link).toHaveAttribute("href", "https://catalog.example/episode/3");
  await expect(link).toHaveAttribute("rel", "noreferrer");
  await expect(page.getByText("javascript:alert(1)")).toBeVisible();
  await expect(page.getByRole("link", { name: "javascript:alert(1)" })).toHaveCount(0);
  await page.getByRole("tab", { name: "State" }).click();
  await expect(page.getByRole("region", { name: "Current state" }).getByText("Yes")).toBeVisible();
  const history = page.getByRole("region", { name: "Activity history" });
  await expect(history.getByText("2026-04-05")).toBeVisible();
  await history.getByRole("button", { name: "Load earlier activity" }).click();
  await expect(history.getByText("2026-04-04")).toBeVisible();
  expect(episodePages).toBe(1);
  await page.getByRole("button", { name: "Close details" }).click();
  await page.getByRole("button", { name: "Scan Fixture Catalog", exact: true }).click();
  await expect.poll(() => [scans, episodePages]).toEqual([1, 2]);
  await expect(page.getByText("Scanned", { exact: true })).toBeVisible();
});

test("the catalog follows a scan started elsewhere and its scheduled retry", async ({ page }) => {
  await page.clock.install();
  let status: "failed" | "running" | "complete" = "failed";
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/connections") return json(route, [{ ...connection, sources: [source] }]);
    if (path.endsWith("/scans/latest"))
      return json(
        route,
        status === "failed"
          ? { ...refreshScan("failed"), error: "Server offline", retryAt: Date.now() + 10_000 }
          : { ...refreshScan(status), id: "retry" },
      );
    if (path === `/api/v1/sources/${sourceId}/items`)
      return json(route, catalogPage(status === "complete" ? [catalogEntry("New arrival", "new")] : []));
    return fallback(route);
  });
  await page.goto(`/catalog?connection=${connectionId}&source=${sourceId}`);
  await page.getByRole("button", { name: "Scan details" }).click();
  await expect(page.getByText("Server offline")).toBeVisible();
  await expect(page.getByText(/Trakkin will scan again/)).toBeVisible();
  await page.keyboard.press("Escape");
  status = "running";
  await page.clock.fastForward(16_000);
  await expect(page.getByText(/Scanning library/)).toBeVisible();
  await expect(page.getByRole("button", { name: "Scan library" })).toBeHidden();
  status = "complete";
  await page.clock.fastForward(16_000);
  await expect(page.getByRole("button", { name: "Inspect New arrival" })).toBeVisible();
  await page.getByRole("button", { name: "Scan details" }).click();
  await expect(page.getByText("1 item scanned.")).toBeVisible();
});

test("step through items without leaving the catalog or taking arrow keys from tabs", async ({ page }) => {
  const entries = [catalogEntry("Sunrise", "first"), catalogEntry("Sunset", "second")];
  const items = `/api/v1/sources/${sourceId}/items`;
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/connections") return json(route, [{ ...connection, sources: [source] }]);
    if (path === items) return json(route, catalogPage(entries));
    if (path.endsWith("/events")) return json(route, { events: [], nextCursor: null });
    const entry = entries.find(({ item }) => path === `${items}/${utf8Hex(item.key)}`);
    if (entry) return json(route, entry.item);
    return fallback(route);
  });
  await page.goto(`/catalog?connection=${connectionId}&source=${sourceId}`);
  await page.getByRole("button", { name: "Inspect Sunrise" }).click();
  const first = inspector(page, "Sunrise");
  await first.getByRole("tab", { name: "Overview" }).press("ArrowRight");
  await expect(first.getByRole("tab", { name: "State & history" })).toBeFocused();
  await first.getByRole("button", { name: "Next catalog item" }).click();
  const second = inspector(page, "Sunset");
  await expect(second.getByRole("button", { name: "Next catalog item" })).toHaveAttribute("aria-disabled", "true");
  await expect(page).toHaveURL(/entry=second/);
  await page.keyboard.press("ArrowLeft");
  await expect(first).toBeVisible();
  await page.keyboard.press("ArrowRight");
  await second.getByRole("button", { name: "Close details" }).click();
  await expect(page.getByRole("button", { name: "Inspect Sunset" })).toBeFocused();
});

test("switching libraries clears the previous search and shows progress in both views", async ({ page }) => {
  const completed = catalogEntry("Seasons", "seasons", true);
  completed.item.state = {
    tracked: true,
    fields: [
      { field: { kind: "completed" }, value: { kind: "flag", value: true } },
      { field: { kind: "rating" }, value: { kind: "rating", value: "8.5" } },
    ],
  };
  const entry = catalogEntry("Northstar", "north");
  entry.item.extents = [{ axis: "episode", count: 12, complete: true }];
  entry.item.state = {
    tracked: true,
    fields: [
      { field: { kind: "progress", axis: "episode" }, value: { kind: "count", value: 4 } },
      { field: { kind: "rating" }, value: { kind: "rating", value: "8.5" } },
    ],
  };
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/connections")
      return json(route, [
        { ...connection, sources: [source] },
        {
          ...connection,
          id: "second",
          displayName: "Home",
          sources: [{ ...source, id: "shows", displayName: "Series" }],
        },
      ]);
    if (path === `/api/v1/sources/${sourceId}/items`) return json(route, catalogPage([]));
    if (path === "/api/v1/sources/shows/items") return json(route, catalogPage([entry, completed]));
    return fallback(route);
  });
  await page.goto(`/catalog?connection=${connectionId}&source=${sourceId}&q=absent&scope=descendants`);
  await page.getByRole("button", { name: "Switch library" }).click();
  await page.getByRole("menuitem", { name: /Series.*Home/ }).click();
  await expect(page).toHaveURL(/\/catalog\?connection=second&source=shows$/);
  const item = page.getByRole("button", { name: "Inspect Northstar" });
  await expect(item).toContainText("Episode 4 of 12");
  const rating = page.getByRole("button", { name: "Inspect Seasons" }).getByText("8.5");
  await expect(rating).toBeVisible();
  expect(await rating.evaluate((node) => node.scrollWidth <= node.clientWidth)).toBe(true);
  await page.getByRole("tab", { name: "List view" }).click();
  await expect(item).toContainText("Episode 4 of 12");
  await expect(item).toHaveAccessibleDescription(/Rating 8.5/);
});
