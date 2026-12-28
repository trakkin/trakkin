import type { MappingCatalogItem, MappingResult } from "#/lib/api/generated/client.ts";
import { utf8Hex } from "#/lib/api/scalars.ts";
import { checked, claim, corrected, fingerprint, mappingPage, original, state } from "#tests/e2e/mappings/fixtures.ts";
import { fallback, json, localMappingSource, mockApi } from "#tests/support/api.ts";
import { expect, expectNoHorizontalOverflow, test } from "#tests/support/app.ts";
import { catalogEntry, noArtwork } from "#tests/support/catalog.ts";
import { inspectMapping } from "#tests/support/mappings.ts";

const example: MappingCatalogItem = {
  reference: "example.registry://movie/603",
  direct: true,
  connectionId: "cinema",
  sourceId: "films",
  connectionName: "Home",
  sourceName: "Films",
  itemKey: "movie/42",
  title: "The Matrix",
  artwork: { ...noArtwork, portrait: "/api/v1/sources/films/items/6d/artwork/portrait" },
};

test("mapping hints combine source, relationship and exact reference filters with catalog context", async ({
  page,
}) => {
  const requests: URL[] = [];
  const item: MappingResult = { ...claim("known", original, ["local"]), catalogItems: [example] };
  const items = [item, claim("unmatched", corrected, ["local"])];
  const details = catalogEntry(example.title, example.itemKey).item;
  details.metadata = {
    genres: {
      label: "Genres",
      values: [
        { kind: "text", value: "Action" },
        { kind: "text", value: "Sci-Fi" },
      ],
    },
    edition: { label: "", values: [{ kind: "integer", value: 0 }] },
    dubbed: { label: "Dubbed", values: [{ kind: "boolean", value: false }] },
  };
  let inspections = 0;
  await mockApi(page, async (route) => {
    const url = new URL(route.request().url());
    if (url.pathname === "/api/v1/mappings/state") return json(route, state(items));
    if (url.pathname === "/api/v1/mappings/sources") return json(route, { fingerprint, sources: [localMappingSource] });
    if (url.pathname === "/api/v1/mappings") {
      requests.push(url);
      return json(route, mappingPage(items));
    }
    if (url.pathname === `/api/v1/sources/${example.sourceId}/items/${utf8Hex(example.itemKey)}`) {
      inspections++;
      return json(route, details);
    }
    return fallback(route);
  });
  await page.goto("/mappings");
  const row = page.getByRole("button", { name: "The Matrix" });
  await expect(row).toContainText("example.identities://title/tt0133093");
  await expect(row).toContainText(example.connectionName);
  expect(inspections).toBe(0);
  const mapping = await inspectMapping(page, "The Matrix");
  const link = mapping.getByRole("link", { name: "Films \u00b7 Home" });
  await expect(mapping).toContainText("Genres: Action, Sci-Fi");
  await expect(mapping).toContainText("edition: 0");
  await expect(mapping).toContainText("Dubbed: false");
  await expect(mapping).toContainText("Not in your catalog");
  expect(inspections).toBe(1);
  await expectNoHorizontalOverflow(page);
  const url = new URL((await link.getAttribute("href"))!, page.url());
  expect(url.pathname).toBe("/catalog");
  expect(url.searchParams.get("entry")).toBe("movie/42");
  expect(url.searchParams.get("source")).toBe("films");
  await page.keyboard.press("Escape");
  await expect(mapping).toHaveCount(0);
  await expect(row).toBeFocused();
  const search = page.getByRole("search", { name: "Mappings search" });
  for (const [field, value] of [
    ["Source", "Local changes"],
    ["Relationship", "Equivalence"],
  ]) {
    await search.getByRole("button", { name: "Add filter" }).click();
    await search.getByRole("option", { name: field, exact: true }).click();
    await search.getByRole("option", { name: value, exact: true }).click();
    await expect(search.getByRole("button", { name: "Edit " + field + ": " + value })).toBeVisible();
  }
  const input = search.getByRole("combobox");
  await input.fill("/ref");
  await input.press("Enter");
  await input.fill("example.registry://movie/603");
  await input.press("Enter");
  await expect.poll(() => requests.at(-1)?.searchParams.get("endpoint")).toBe(example.reference);
  expect(requests.at(-1)?.searchParams.get("operator")).toBe("equivalence");
  expect(requests.at(-1)?.searchParams.get("source")).toBe("local");
  await input.fill("Matrix & notes");
  await expect.poll(() => requests.at(-1)?.searchParams.get("search")).toBe("Matrix & notes");
  await page.reload();
  await expect(input).toHaveValue("Matrix & notes");
  await search.getByRole("button", { name: "Clear filters" }).click();
  await expect(page).toHaveURL(/\/mappings\?q=Matrix\+%26\+notes$/);
  await search.getByRole("button", { name: "Clear mappings search" }).click();
  await expect(page).toHaveURL(/\/mappings$/);
  await page.keyboard.press("Escape");
  await page.keyboard.press("Tab");
  await page.keyboard.press("/");
  await expect(input).toBeFocused();
  await expectNoHorizontalOverflow(page);
});

test("mapping records show authored validity and selected origins without runtime outcomes", async ({ page }) => {
  const effective = claim("effective", original);
  const shadowed = claim("shadowed", corrected, ["local", "community"]);
  const partial = claim("partial", "[a://1,a://2] <=> [b://1,b://2]", ["local"]);
  const items = [effective, shadowed, partial];
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/mappings/state") return json(route, state(items));
    if (path === "/api/v1/mappings") return json(route, mappingPage(items));
    if (path === "/api/v1/mappings/sources")
      return json(route, {
        fingerprint,
        sources: [
          { ...localMappingSource, id: "community", displayName: "Community mappings", kind: "git", priority: 0 },
          { ...localMappingSource, priority: 1 },
        ],
      });
    return fallback(route);
  });
  await page.goto("/mappings");
  const rows = page.getByRole("list", { name: "Mapping claims" }).getByRole("listitem");
  await expect(rows.nth(1).getByText("Valid", { exact: true })).toBeVisible();
  await expect(rows.nth(2).getByText("Valid", { exact: true })).toBeVisible();
  await expect(rows.nth(2)).toContainText("a://1 +1");
  const mapping = await inspectMapping(page, "example.registry://movie/604");
  await expect(mapping.getByRole("listitem").filter({ hasText: "In use" })).toContainText("Local changes");
  await expect(mapping.getByRole("listitem").filter({ hasText: "Community mappings" })).toBeVisible();
  await expectNoHorizontalOverflow(page);
});

test("mapping views navigate to paginated local changes and preserve other filters", async ({ page }) => {
  const local = claim("local-one", corrected, ["local"]);
  const second = claim("local-two", "a://1 <=> b://1", ["local"]);
  const requests: URL[] = [];
  await mockApi(page, async (route) => {
    const url = new URL(route.request().url());
    if (url.pathname === "/api/v1/mappings/state") return json(route, state([local, second]));
    if (url.pathname === "/api/v1/mappings") {
      requests.push(url);
      return json(route, {
        ...state([local, second]),
        items: [url.searchParams.has("cursor") ? second : local],
        nextCursor: url.searchParams.has("cursor") ? null : "next",
      });
    }
    return fallback(route);
  });
  await page.goto("/mappings/sources");
  await page.getByRole("button", { name: "Actions for Local", exact: true }).click();
  await page.getByRole("menuitem", { name: "View local changes", exact: true }).click();
  await expect(page).toHaveURL(/\/mappings\?source=local&catalog=false$/);
  await expect(
    page.getByRole("navigation", { name: "Mapping views" }).getByRole("link", { name: "Records", exact: true }),
  ).toHaveAttribute("aria-current", "page");
  const list = page.getByRole("list", { name: "Mapping claims" });
  await expect(list).toContainText("movie/604");
  expect(requests.at(-1)?.searchParams.get("source")).toBe("local");
  await page.getByRole("button", { name: "Next page", exact: true }).click();
  await expect(list).toContainText("a://1");
  await expect(page.getByLabel("Mapping records").getByRole("definition")).toHaveText(["2", "2", "0"]);
  expect(requests.at(-1)?.searchParams.get("source")).toBe("local");
  expect(requests.at(-1)?.searchParams.get("cursor")).toBe("next");
  await page.goto("/mappings?source=local&endpoint=a%3A%2F%2F1");
  await page.getByRole("button", { name: "Remove Source: Local changes", exact: true }).click();
  await expect(page).toHaveURL(/\/mappings\?endpoint=a%3A%2F%2F1$/);
  await expect.poll(() => requests.at(-1)?.searchParams.has("source")).toBe(false);
  expect(requests.at(-1)?.searchParams.get("endpoint")).toBe("a://1");
  await page.goto("/mappings?source=local&endpoint=a%3A%2F%2F1");
  await page.getByRole("button", { name: "Remove Reference: a://1", exact: true }).click();
  await expect(page).toHaveURL(/\/mappings\?source=local$/);
  await expect.poll(() => requests.at(-1)?.searchParams.has("endpoint")).toBe(false);
  expect(requests.at(-1)?.searchParams.get("source")).toBe("local");
  await page
    .getByRole("navigation", { name: "Mapping views" })
    .getByRole("link", { name: "Sources", exact: true })
    .click();
  await expect(
    page.getByRole("navigation", { name: "Mapping views" }).getByRole("link", { name: "Sources", exact: true }),
  ).toHaveAttribute("aria-current", "page");
  await expectNoHorizontalOverflow(page);
});

test("claims remain searchable and paginated with visible decisions", async ({ page }) => {
  const queries: URL[] = [];
  await mockApi(page, async (route) => {
    const url = new URL(route.request().url());
    if (url.pathname === "/api/v1/mappings/state") return json(route, state([claim("first", original)]));
    if (url.pathname === "/api/v1/mappings") {
      queries.push(url);
      const second = url.searchParams.has("cursor");
      return json(route, {
        ...state([claim("first", original), claim("second", corrected)]),
        items: [claim(second ? "second" : "first", second ? corrected : original, ["community"], ["#@note Reviewed"])],
        nextCursor: second ? null : "next",
      });
    }
    return fallback(route);
  });
  await page.goto("/mappings");
  const list = page.getByRole("list", { name: "Mapping claims" });
  await expect(list).toContainText("movie/603");
  await expect(page.getByRole("button", { name: "New mapping", exact: true })).toBeEnabled();
  const mapping = await inspectMapping(page, "movie/603");
  await expect(mapping).toContainText("#@note Reviewed");
  await expect(mapping.getByRole("button", { name: "Delete", exact: true })).toHaveCount(0);
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "Next page" }).click();
  await expect(list).toContainText("movie/604");
  expect(queries.at(-1)?.searchParams.get("expectedFingerprint")).toBe(fingerprint);
  await page.getByRole("button", { name: "Previous page" }).click();
  await page.getByRole("combobox", { name: "Search mappings" }).fill("Matrix");
  await expect.poll(() => queries.at(-1)?.searchParams.get("search")).toBe("Matrix");
  expect(queries.at(-1)?.searchParams.has("cursor")).toBe(false);
  await expectNoHorizontalOverflow(page);
});

test("mapping rows distinguish decisions and keep technical details out of the main scan", async ({ page }) => {
  const episodes = claim("episodes", "example.tracker://show/1 <=> example.alternate://show/1", ["mirror"]);
  episodes.form.left.selections[0].target = "episode";
  episodes.form.left.selections[0].predicates = [
    { name: "season", kind: "exact", value: "1" },
    { name: "episode", kind: "range", lower: "1", upper: "26" },
  ];
  const items: MappingResult[] = [
    claim("verified", original, ["local", "mirror"], ["#@note Verified against both catalogs"]),
    episodes,
    {
      ...claim(
        "excluded",
        "example.identities://title/tt0234215 <=> example.registry://movie/604",
        ["local"],
        ["#@note Different editions; keep separate"],
      ),
      rejected: true,
    },
  ];
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/mappings/state") return json(route, state(items));
    if (path === "/api/v1/mappings") return json(route, mappingPage(items));
    if (path === "/api/v1/mappings/sources") {
      return json(route, {
        fingerprint,
        sources: [
          localMappingSource,
          {
            ...localMappingSource,
            id: "mirror",
            kind: "git",
            displayName: "Community review and alternate editions",
            url: "https://example.com/mappings.git",
            branch: "main",
            intervalMinutes: 60,
          },
        ],
      });
    }
    return fallback(route);
  });
  await page.goto("/mappings");
  const rows = page.getByRole("list", { name: "Mapping claims" }).getByRole("listitem");
  await expect(rows).toHaveCount(3);
  await expect(rows.nth(0)).toContainText("Valid");
  await expect(rows.nth(0)).not.toContainText("Verified against both catalogs");
  await expect(rows.nth(1)).toContainText("Season 1 \u00b7 Episode 1\u201326");
  await expect(rows.nth(2)).toContainText("Excluded");
  await expectNoHorizontalOverflow(page);
  const mapping = await inspectMapping(page, "example.registry://movie/604");
  await expect(mapping).toContainText("Different editions; keep separate");
  await expect(mapping.getByRole("button", { name: "Restore", exact: true })).toBeVisible();
  await expectNoHorizontalOverflow(page);
  const remove = mapping.getByRole("button", { name: "Delete", exact: true });
  await remove.click();
  const confirmation = page.getByRole("alertdialog", { name: "Delete mapping?" });
  await expect(confirmation).toBeVisible();
  await expect(confirmation).toHaveAccessibleDescription(items[2].canonicalStatement);
  await expect(confirmation).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(confirmation.getByRole("button", { name: "Cancel", exact: true })).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(confirmation).toHaveCount(0);
  await expect(remove).toBeFocused();
});

test("record changes discard stale queries and reload status", async ({ page }) => {
  let statusReads = 0;
  await mockApi(page, async (route) => {
    const url = new URL(route.request().url());
    if (url.pathname === "/api/v1/mappings/state")
      return json(route, state([claim("new", corrected)], ++statusReads === 1 ? fingerprint : "new"));
    if (url.pathname === "/api/v1/mappings") {
      if (url.searchParams.get("expectedFingerprint") === fingerprint)
        return json(route, { code: "mappings_changed", message: "Mappings changed", fieldProblems: [] }, 409);
      return json(route, mappingPage([claim("new", corrected)], "new"));
    }
    return fallback(route);
  });
  await page.goto("/mappings");
  await expect(page.getByRole("list", { name: "Mapping claims" })).toContainText("movie/604");
  expect(statusReads).toBe(2);
});

test("the list starts with mappings for the catalog and can include every other mapping", async ({ page }) => {
  const items = [
    { ...claim("in-catalog", original), catalogItems: [example] },
    { ...claim("off-catalog", "a://uncollected <=> b://uncollected"), rejected: true },
  ];
  const filters: boolean[] = [];
  await mockApi(page, async (route) => {
    const url = new URL(route.request().url());
    if (url.pathname === "/api/v1/mappings/state") return json(route, state(items));
    if (url.pathname === "/api/v1/mappings/sources") return json(route, { fingerprint, sources: [localMappingSource] });
    if (url.pathname === "/api/v1/mappings") {
      const filtered = url.searchParams.get("catalogOnly") === "true";
      filters.push(filtered);
      const matches = filtered ? items.filter((item) => item.catalogItems.length) : items;
      return json(route, mappingPage(matches));
    }
    return fallback(route);
  });
  await page.goto("/mappings");
  const rows = page.getByRole("list", { name: "Mapping claims" }).getByRole("listitem");
  await expect(rows).toHaveCount(1);
  await expect(rows).toContainText("The Matrix");
  const totals = page.getByLabel("Mapping records").getByRole("definition");
  await expect(totals).toHaveText(["1", "1", "0"]);
  const filter = page.getByRole("switch", { name: "In catalog", exact: true });
  await expect(filter).toBeChecked();
  await filter.click();
  await expect(filter).not.toBeChecked();
  await expect(rows).toHaveCount(2);
  await expect(totals).toHaveText(["2", "1", "1"]);
  await expect(page).toHaveURL(/\/mappings\?catalog=false$/);
  await filter.click();
  await expect(rows).toHaveCount(1);
  await expect(page).toHaveURL(/\/mappings$/);
  await expect(totals).toHaveText(["1", "1", "0"]);
  expect(filters).toEqual([true, false, true]);
  await expectNoHorizontalOverflow(page);
});

test("a search with nothing in the catalog can widen to every mapping", async ({ page }) => {
  const item = claim("off-catalog", original);
  await mockApi(page, async (route) => {
    const url = new URL(route.request().url());
    if (url.pathname === "/api/v1/mappings/state") return json(route, state([item]));
    if (url.pathname === "/api/v1/mappings") {
      const items = url.searchParams.has("catalogOnly") ? [] : [item];
      return json(route, mappingPage(items));
    }
    return fallback(route);
  });
  await page.goto("/mappings?q=Matrix");
  await expect(page.getByRole("status")).toContainText("No mappings in your catalog");
  await expect(page.getByLabel("Mapping records").getByRole("definition")).toHaveText(["0", "0", "0"]);
  await page.getByRole("button", { name: "Show all mappings" }).click();
  await expect(page).toHaveURL(/\/mappings\?q=Matrix&catalog=false$/);
  await expect(page.getByRole("list", { name: "Mapping claims" })).toContainText("movie/603");
});

test("catalog refresh reloads matches and preserves drafts at the same corpus revision", async ({ page }) => {
  const item = claim("item", original, ["local"]);
  let inCatalog = false;
  const reload = Promise.withResolvers<void>();
  await mockApi(page, async (route) => {
    const request = route.request();
    const url = new URL(request.url());
    if (url.pathname === "/api/v1/mappings/state") {
      if (inCatalog) await reload.promise;
      return json(route, state([item]));
    }
    if (url.pathname === "/api/v1/mappings/check") return json(route, checked(request.postDataJSON()));
    if (url.pathname === "/api/v1/mappings/sources") return json(route, { fingerprint, sources: [localMappingSource] });
    if (url.pathname === "/api/v1/mappings")
      return json(route, mappingPage([{ ...item, catalogItems: inCatalog ? [example] : [] }]));
    if (url.pathname === `/api/v1/sources/${example.sourceId}/items/${utf8Hex(example.itemKey)}`)
      return json(route, catalogEntry(example.title, example.itemKey).item);
    return fallback(route);
  });
  await page.goto("/mappings");
  await expect(page.getByRole("list", { name: "Mapping claims" })).not.toContainText("The Matrix");
  inCatalog = true;
  await page.getByRole("button", { name: "Refresh mappings", exact: true }).click();
  const mapping = await inspectMapping(page, "movie/603");
  await mapping.getByRole("button", { name: "Edit mapping", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "Edit mapping", exact: true });
  await dialog.getByRole("tab", { name: "DSL" }).click();
  const editor = dialog.getByRole("textbox", { name: "Mapping DSL", exact: true });
  await editor.fill(corrected);
  reload.resolve();
  await expect(page.getByRole("list", { name: "Mapping claims", includeHidden: true })).toContainText("The Matrix");
  await expect(editor).toHaveValue(corrected);
});

test("search cancels the pending continuation for the previous mapping query", async ({ page }) => {
  const releasePage = Promise.withResolvers<void>();
  const continuation = (url: string) => new URL(url).searchParams.get("cursor") === "more";
  await mockApi(page, async (route) => {
    const url = new URL(route.request().url());
    if (url.pathname === "/api/v1/mappings/state") return json(route, state([claim("first", original)]));
    if (url.pathname !== "/api/v1/mappings") return fallback(route);
    if (continuation(route.request().url())) {
      await releasePage.promise;
      return json(route, mappingPage([claim("old", original)]));
    }
    if (url.searchParams.get("search") === "revised") return json(route, mappingPage([claim("new", corrected)]));
    return json(route, { ...mappingPage([claim("first", original)]), nextCursor: "more" });
  });
  await page.goto("/mappings");
  const claims = page.getByRole("list", { name: "Mapping claims" });
  await expect(claims).toContainText("movie/603");
  try {
    const pending = page.waitForRequest((request) => continuation(request.url()));
    await page.getByRole("button", { name: "Next page", exact: true }).click();
    const request = await pending;
    const aborted = page.waitForEvent("requestfailed", (failed) => failed === request);
    await page.getByRole("combobox", { name: "Search mappings" }).fill("revised");
    await aborted;
    await expect(claims).toContainText("movie/604");
    await expect(claims).not.toContainText("movie/603");
  } finally {
    releasePage.resolve();
  }
});

test("a catalog-filter cursor conflict restarts its query even when the corpus revision is unchanged", async ({
  page,
}) => {
  const first = claim("first", original);
  const fresh = claim("fresh", corrected);
  let changed = false;
  await mockApi(page, async (route) => {
    const url = new URL(route.request().url());
    if (url.pathname === "/api/v1/mappings/state") return json(route, state([first, fresh]));
    if (url.pathname === "/api/v1/mappings/sources") return json(route, { fingerprint, sources: [localMappingSource] });
    if (url.pathname === "/api/v1/mappings") {
      expect(url.searchParams.get("catalogOnly")).toBe("true");
      if (url.searchParams.has("cursor")) {
        changed = true;
        return json(route, { code: "mappings_changed", message: "Catalog changed", fieldProblems: [] }, 409);
      }
      return json(route, {
        ...state(changed ? [fresh] : [first, fresh]),
        items: changed ? [fresh] : [first],
        nextCursor: changed ? null : "old-catalog-cursor",
      });
    }
    return fallback(route);
  });
  await page.goto("/mappings");
  await expect(page.getByRole("list", { name: "Mapping claims" })).toContainText("movie/603");
  await page.getByRole("button", { name: "Next page", exact: true }).click();
  await expect(page.getByRole("list", { name: "Mapping claims" })).toContainText("movie/604");
  await expect(page.getByRole("button", { name: "Next page", exact: true })).toBeDisabled();
});

test("mapping navigation follows the inspected record and restores focus there", async ({ page }) => {
  const items = [claim("original", original), claim("corrected", corrected)];
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/mappings/state") return json(route, state(items));
    if (path === "/api/v1/mappings") return json(route, mappingPage(items));
    return fallback(route);
  });
  await page.goto("/mappings");
  const panel = await inspectMapping(page, "movie/603");
  await panel.getByRole("button", { name: "Next mapping" }).click();
  await expect(panel).toContainText(corrected);
  await page.keyboard.press("ArrowLeft");
  await expect(panel).toContainText(original);
  await page.keyboard.press("ArrowRight");
  await page.keyboard.press("Escape");
  await expect(page.getByRole("button", { name: /movie\/604/ })).toBeFocused();
});
