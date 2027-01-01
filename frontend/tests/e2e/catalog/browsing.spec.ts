import { utf8Hex } from "#/lib/api/scalars.ts";
import { mockApi, reply } from "#tests/support/api.ts";
import { expect, test } from "#tests/support/app.ts";
import { catalogEntry, catalogPage, libraryPage } from "#tests/support/catalog.ts";
import { connection, library, scan } from "#tests/support/connections.ts";

test("a series opens its episodes, and a scan from there shows new ones", async ({ page }) => {
  const series = catalogEntry("Northstar", "media/northstar", true);
  const episode = catalogEntry("Third episode", "episode/3");
  const text = (value: string) => ({ kind: "text" as const, value });
  episode.item.metadata = {
    summary: { label: "Description", values: [text("Episode two is missing.")] },
    url: { label: "Library", values: [text("https://catalog.example/episode/3"), text("javascript:alert(1)")] },
  };
  episode.item.state = {
    tracked: true,
    fields: [{ field: { kind: "completed" }, value: { kind: "flag", value: true } }],
  };
  const watched = (id: string, kind: string, value: string) => ({
    id,
    event: { kind, time: { kind: "date", value }, item: episode.item.key, references: [] },
  });
  let scans = 0;
  let reads = 0;
  await mockApi(page, {
    "GET /connections": [connection()],
    "GET /libraries/*/items": ({ query }) => {
      if (!query.has("parent")) return catalogPage([series]);
      reads += 1;
      return catalogPage([episode]);
    },
    "GET /libraries/*/items/*": episode.item,
    "GET /libraries/*/items/*/events": ({ query }) =>
      query.has("cursor")
        ? { events: [watched("earlier", "started", "2026-04-04")] }
        : { events: [watched("latest", "completed", "2026-04-05")], nextCursor: "earlier" },
    "POST /libraries/*/scans": () => {
      scans += 1;
      return scan();
    },
  });
  await page.goto("/catalog");
  await page.getByRole("button", { name: /^Open connection/ }).click();
  await page.getByRole("button", { name: /^Open library/ }).click();
  await page.getByRole("button", { name: "Browse Northstar" }).click();
  await page.getByRole("button", { name: "Inspect Third episode" }).click();
  await expect(page.getByText("Episode two is missing.")).toBeVisible();
  const link = page.getByRole("link", { name: "https://catalog.example/episode/3" });
  await expect(link).toHaveAttribute("rel", "noopener noreferrer");
  await expect(page.getByText("javascript:alert(1)")).toBeVisible();
  await expect(page.getByRole("link", { name: "javascript:alert(1)" })).toHaveCount(0);
  await page.getByRole("tab", { name: "State" }).click();
  await expect(page.getByRole("region", { name: "Current state" }).getByText("Yes")).toBeVisible();
  const history = page.getByRole("region", { name: "Activity history" });
  await expect(history.getByText("2026-04-05")).toBeVisible();
  await history.getByRole("button", { name: "Load older activity" }).click();
  await expect(history.getByText("2026-04-04")).toBeVisible();
  expect(reads).toBe(1);
  await page.getByRole("button", { name: "Close details" }).click();
  await page.getByRole("button", { name: "Scan Fixture Catalog", exact: true }).click();
  await expect.poll(() => [scans, reads]).toEqual([1, 2]);
});

test("an item falls back to another picture and then to an icon", async ({ page }) => {
  const artwork = {
    portrait: "/api/v1/libraries/library/items/61/artwork/portrait",
    landscape: "/api/v1/libraries/library/items/61/artwork/landscape",
    square: "/api/v1/libraries/library/items/61/artwork/square",
  };
  const missing = "/api/v1/libraries/library/items/62/artwork/portrait";
  await mockApi(page, {
    "GET /connections": [connection()],
    "GET /libraries/*/items": catalogPage([
      catalogEntry("Complete", "a", false, artwork),
      catalogEntry("Broken", "b", false, { ...artwork, portrait: missing }),
      catalogEntry("Bare", "c"),
    ]),
    "GET /libraries/library/items/61/artwork/*": reply({
      contentType: "image/svg+xml",
      body: '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><circle r="8" cx="10" cy="10"/></svg>',
    }),
  });
  await page.goto(libraryPage);
  const entry = (name: string) => page.getByRole("button", { name: `Inspect ${name}`, exact: true });
  await expect(entry("Complete").locator("img")).toHaveAttribute("src", artwork.portrait);
  await expect(entry("Broken").locator("img")).toHaveAttribute("src", artwork.square);
  await expect(entry("Bare").locator("img")).toHaveCount(0);
  await page.getByRole("tab", { name: "List view" }).click();
  await expect(entry("Complete").locator("img")).toHaveAttribute("src", artwork.square);
});

test("keyboard focus follows from a library to its item and back", { tag: "@firefox" }, async ({ page }) => {
  const { item, ...entry } = catalogEntry("Northstar", "movie/1");
  await mockApi(page, {
    "GET /connections": [connection()],
    "GET /libraries/*/items": catalogPage([{ item, ...entry }]),
    "GET /libraries/*/items/*": item,
  });
  await page.goto("/catalog");
  await page.getByRole("tab", { name: "List view" }).click();
  const account = page.getByRole("button", { name: /^Open connection/ });
  const films = page.getByRole("button", { name: /^Open library/ });
  const row = page.getByRole("button", { name: "Inspect Northstar" });
  const back = page.getByRole("button", { name: "Back one level" });
  await account.press("Enter");
  await expect(films).toBeFocused();
  await films.press("Enter");
  await row.press("Enter");
  await expect(row).toHaveAttribute("aria-pressed", "true");
  await page.keyboard.press("Escape");
  await expect(row).toHaveAttribute("aria-pressed", "false");
  await expect(row).toBeFocused();
  await back.click();
  await expect(films).toBeFocused();
  await back.click();
  await expect(account).toBeFocused();
});

test("another library opens without the previous search and shows its progress", async ({ page }) => {
  const entry = catalogEntry("Northstar", "north");
  entry.item.extents = [{ axis: "episode", count: 12, complete: true }];
  entry.item.state = {
    tracked: true,
    fields: [
      { field: { kind: "progress", axis: "episode" }, value: { kind: "count", value: 4 } },
      { field: { kind: "rating" }, value: { kind: "rating", value: "8.5" } },
    ],
  };
  const series = library({ id: "shows", displayName: "Series" });
  await mockApi(page, {
    "GET /connections": [connection(), connection({ id: "second", displayName: "Home", libraries: [series] })],
    "GET /libraries/shows/items": catalogPage([entry]),
    "GET /libraries/*/items": catalogPage([]),
  });
  await page.goto(`${libraryPage}&q=absent&scope=descendants`);
  await page
    .getByRole("navigation", { name: "Catalog hierarchy" })
    .getByRole("button", { name: "Connections" })
    .click();
  await page.getByRole("button", { name: "Open connection Home" }).click();
  await page.getByRole("button", { name: "Open library Series" }).click();
  await expect(page).toHaveURL(/\/catalog\?connection=second&library=shows$/);
  const item = page.getByRole("button", { name: "Inspect Northstar" });
  await expect(item).toContainText("Episode 4 of 12");
  await page.getByRole("tab", { name: "List view" }).click();
  await expect(item).toHaveAccessibleDescription(/Rating 8.5/);
});

test("a scan started elsewhere is followed until its items appear", { tag: "@mobile" }, async ({ page }) => {
  await page.clock.install();
  let latest = () => scan({ status: "failed", error: "Server offline", retryAt: Date.now() + 10_000 });
  let items = catalogPage([]);
  await mockApi(page, {
    "GET /connections": [connection()],
    "GET /libraries/*/scans/latest": () => latest(),
    "GET /libraries/*/items": () => items,
  });
  await page.goto(libraryPage);
  const controls = page.getByRole("group", { name: "Library scan" });
  const details = controls.getByRole("button", { name: "Scan details" });
  await expect(details).toHaveAccessibleDescription("Retry scheduled");
  await details.click();
  await expect(page.getByText("Server offline")).toBeVisible();
  await expect(page.getByText(/Trakkin will scan again/)).toBeVisible();
  await page.keyboard.press("Escape");
  latest = () => scan({ id: "retry", status: "running", itemCount: 0 });
  await page.clock.fastForward(16_000);
  await expect(page.getByText(/Scanning library/)).toBeVisible();
  await expect(controls.getByRole("button", { name: "Scan Fixture Catalog" })).toBeDisabled();
  await details.click();
  await expect(page.getByRole("dialog", { name: "Scan details" })).toHaveText("Scanning");
  latest = () => scan({ id: "retry" });
  items = catalogPage([catalogEntry("New arrival", "new")]);
  await page.clock.fastForward(16_000);
  await expect(page.getByRole("button", { name: "Inspect New arrival" })).toBeVisible();
  await expect(page.getByText("1 item scanned.")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(details).toBeFocused();
});

test("the chosen view applies to other tabs and survives a reload", async ({ page, context }) => {
  await mockApi(context, {
    "GET /connections": [connection()],
    "GET /libraries/*/items": catalogPage([catalogEntry("Northstar", utf8Hex("north"))]),
  });
  const other = await context.newPage();
  await page.goto(libraryPage);
  await other.goto(libraryPage);
  await page.getByRole("tab", { name: "List view" }).click();
  await expect(other.getByRole("tab", { name: "List view" })).toHaveAttribute("aria-selected", "true");
  await page.reload();
  await expect(page.getByRole("tab", { name: "List view" })).toHaveAttribute("aria-selected", "true");
});
