import type { MappingResult } from "#/lib/api/generated/client.ts";
import { utf8Hex } from "#/lib/api/scalars.ts";
import { checked, claim, corrected, fingerprint, original, state } from "#tests/e2e/mappings/fixtures.ts";
import { fallback, json, localMappingSource, mockApi } from "#tests/support/api.ts";
import { expect, expectNoHorizontalOverflow, test } from "#tests/support/app.ts";
import { catalogEntry, noArtwork } from "#tests/support/catalog.ts";

test("mapping hints combine source, relationship and exact reference filters with catalog context", async ({
  page,
}) => {
  const requests: URL[] = [];
  const example = {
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
  const item: MappingResult = { ...claim("known", original, ["local"]), inCatalog: true, catalogItems: [example] };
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
      return json(route, { fingerprint, items });
    }
    if (url.pathname === `/api/v1/sources/${example.sourceId}/items/${utf8Hex(example.itemKey)}`) {
      inspections++;
      return json(route, details);
    }
    return fallback(route);
  });
  await page.goto("/mappings");
  const row = page.getByRole("listitem").filter({ hasText: original });
  await expect(row.locator("summary")).toContainText("The Matrix");
  expect(inspections).toBe(0);
  await expect(row.locator("summary")).not.toContainText("Films");
  await row.locator("summary").click();
  const link = row.getByRole("link", { name: /The Matrix/ });
  await expect(link).toContainText("Home \u00b7 Films");
  const match = row.getByRole("region", { name: "In catalog" });
  await expect(match).toContainText("Genres: Action, Sci-Fi");
  await expect(match).toContainText("edition: 0");
  await expect(match).toContainText("Dubbed: false");
  expect(inspections).toBe(1);
  await expectNoHorizontalOverflow(page);
  const url = new URL((await link.getAttribute("href"))!, page.url());
  expect(url.pathname).toBe("/catalog");
  expect(url.searchParams.get("entry")).toBe("movie/42");
  expect(url.searchParams.get("source")).toBe("films");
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
  const effective = { ...claim("effective", original), selectedSource: "community" };
  const shadowed = { ...claim("shadowed", corrected, ["local"]), selectedSource: "local" };
  const partial = claim("partial", "[a://1,a://2] <=> [b://1,b://2]", ["local"]);
  const items = [effective, shadowed, partial];
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/mappings/state") return json(route, state(items));
    if (path === "/api/v1/mappings") return json(route, { fingerprint, items, nextCursor: null });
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
  await rows.nth(1).locator("summary").click();
  await expect(rows.nth(1).getByText("Selected source", { exact: true })).toBeVisible();

  await expect(page.getByRole("region", { name: "Local overrides" })).toHaveCount(0);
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
        fingerprint,
        items: [url.searchParams.has("cursor") ? second : local],
        nextCursor: url.searchParams.has("cursor") ? null : "next",
      });
    }
    return fallback(route);
  });
  await page.goto("/mappings/sources");
  await page.getByRole("button", { name: "Actions for Local", exact: true }).click();
  await page.getByRole("menuitem", { name: "View local changes", exact: true }).click();
  await expect(page).toHaveURL(/\/mappings\?source=local$/);
  await expect(
    page.getByRole("navigation", { name: "Mapping views" }).getByRole("link", { name: "Records", exact: true }),
  ).toHaveAttribute("aria-current", "page");
  await expect(page.getByText(corrected, { exact: true })).toBeVisible();
  expect(requests.at(-1)?.searchParams.get("source")).toBe("local");
  await page.getByRole("button", { name: "Next page", exact: true }).click();
  await expect(page.getByText(second.canonicalStatement, { exact: true })).toBeVisible();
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
        fingerprint,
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
  await expect(page.getByRole("button", { name: "Delete mapping" })).toHaveCount(0);
  await expect(list.getByText("Claim ID", { exact: true })).not.toBeVisible();
  await list.locator("summary").click();
  await expect(list.getByText("Claim ID", { exact: true })).toBeVisible();
  await expect(page.getByText("#@note Reviewed", { exact: true })).toBeVisible();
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
  const items: MappingResult[] = [
    {
      ...claim("a".repeat(64), original, ["local", "mirror"], ["#@note Verified against both catalogs"]),
    },
    claim("b".repeat(64), corrected, ["mirror"]),
    claim(
      "c".repeat(64),
      "example.tracker://anime/1 :: episode=1..26 <=> example.alternate://anime/1 :: episode=1..26",
      ["mirror"],
      ["#@note Episode boundaries need review"],
    ),
    {
      ...claim("d".repeat(64), "example.identities://title/tt0234215 <=> example.registry://movie/604", ["local"]),
      rejected: true,
      metadata: ["#@note Different editions; keep separate"],
    },
  ];
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/mappings/state") return json(route, state(items));
    if (path === "/api/v1/mappings") return json(route, { fingerprint, items, nextCursor: null });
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
  await expect(rows).toHaveCount(4);
  await expect(rows.nth(0)).toContainText("Verified against both catalogs");
  await expect(rows.nth(1)).toContainText("Valid");
  await expect(rows.nth(2)).toContainText("Episode boundaries need review");
  await expect(rows.nth(3)).toContainText("Excluded");
  await expect(rows.nth(0).getByText("a".repeat(64), { exact: true })).not.toBeVisible();
  await expectNoHorizontalOverflow(page);
  await rows.nth(0).locator("summary").click();
  await expect(rows.nth(0).getByText("a".repeat(64), { exact: true })).toBeVisible();
  await expectNoHorizontalOverflow(page);
  await rows.nth(0).locator("summary").click();
  const remove = rows.nth(3).getByRole("button", { name: "Delete mapping", exact: true });
  await remove.click();
  const confirmation = page.getByRole("alertdialog", { name: "Delete mapping?" });
  await expect(confirmation).toBeVisible();
  await expect(confirmation).toHaveAccessibleDescription(items[3].canonicalStatement);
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
      return json(route, { fingerprint: "new", items: [claim("new", corrected)], nextCursor: null });
    }
    return fallback(route);
  });
  await page.goto("/mappings");
  await expect(page.getByRole("list", { name: "Mapping claims" })).toContainText("movie/604");
  expect(statusReads).toBe(2);
});

test("the corpus includes off-catalog hierarchies and catalog membership is an optional filter", async ({ page }) => {
  const items = [
    { ...claim("in-catalog", "a://collected :: part=1..12 <=> b://collected :: part=1..12"), inCatalog: true },
    claim("off-catalog", "a://uncollected :: part=1..24 <=> b://uncollected :: part=1..24"),
  ];
  const filters: boolean[] = [];
  await mockApi(page, async (route) => {
    const url = new URL(route.request().url());
    if (url.pathname === "/api/v1/mappings/state") return json(route, state(items));
    if (url.pathname === "/api/v1/mappings/sources") return json(route, { fingerprint, sources: [localMappingSource] });
    if (url.pathname === "/api/v1/mappings") {
      const filtered = url.searchParams.get("catalogOnly") === "true";
      filters.push(filtered);
      return json(route, {
        fingerprint,
        items: filtered ? items.filter((item) => item.inCatalog) : items,
        nextCursor: null,
      });
    }
    return fallback(route);
  });
  await page.goto("/mappings");
  const rows = page.getByRole("list", { name: "Mapping claims" }).getByRole("listitem");
  await expect(rows).toHaveCount(2);
  await expect(rows.nth(0)).toContainText("In catalog");
  await expect(rows.nth(1)).toContainText("Valid");
  await expect(rows.nth(1)).not.toContainText("In catalog");
  const filter = page.getByRole("switch", { name: "In catalog", exact: true });
  await expect(filter).not.toBeChecked();
  await filter.click();
  await expect(filter).toBeChecked();
  await expect(rows).toHaveCount(1);
  await expect(page).toHaveURL(/catalog=true/);
  await filter.click();
  await expect(rows).toHaveCount(2);
  expect(filters).toEqual([false, true, false]);
  await expectNoHorizontalOverflow(page);
});

test("catalog refresh reloads indicators and preserves drafts at the same corpus revision", async ({ page }) => {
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
      return json(route, { fingerprint, items: [{ ...item, inCatalog }], nextCursor: null });
    return fallback(route);
  });
  await page.goto("/mappings");
  const row = page.getByRole("list", { name: "Mapping claims" }).getByRole("listitem");
  await expect(row).not.toContainText("In catalog");
  inCatalog = true;
  await page.getByRole("button", { name: "Refresh mappings", exact: true }).click();
  await page.getByRole("button", { name: "Edit mapping", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "Edit mapping", exact: true });
  await dialog.getByRole("tab", { name: "DSL" }).click();
  const editor = dialog.getByRole("textbox", { name: "Mapping DSL", exact: true });
  await editor.fill(corrected);
  reload.resolve();
  await expect(page.getByRole("list", { name: "Mapping claims", includeHidden: true })).toContainText("In catalog");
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
      return json(route, { fingerprint, items: [claim("old", original)], nextCursor: null });
    }
    if (url.searchParams.get("search") === "revised")
      return json(route, { fingerprint, items: [claim("new", corrected)], nextCursor: null });
    return json(route, { fingerprint, items: [claim("first", original)], nextCursor: "more" });
  });
  await page.goto("/mappings");
  const claims = page.getByRole("list", { name: "Mapping claims" });
  await expect(claims).toContainText(original);
  try {
    const pending = page.waitForRequest((request) => continuation(request.url()));
    await page.getByRole("button", { name: "Next page", exact: true }).click();
    const request = await pending;
    const aborted = page.waitForEvent("requestfailed", (failed) => failed === request);
    await page.getByRole("combobox", { name: "Search mappings" }).fill("revised");
    await aborted;
    await expect(claims).toContainText(corrected);
    await expect(claims).not.toContainText(original);
  } finally {
    releasePage.resolve();
  }
});

test("a catalog-filter cursor conflict restarts its query even when the corpus revision is unchanged", async ({
  page,
}) => {
  const first = { ...claim("first", original), inCatalog: true };
  const fresh = { ...claim("fresh", corrected), inCatalog: true };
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
        fingerprint,
        items: changed ? [fresh] : [first],
        nextCursor: changed ? null : "old-catalog-cursor",
      });
    }
    return fallback(route);
  });
  await page.goto("/mappings?catalog=true");
  await expect(page.getByRole("list", { name: "Mapping claims" })).toContainText(original);
  await page.getByRole("button", { name: "Next page", exact: true }).click();
  await expect(page.getByRole("list", { name: "Mapping claims" })).toContainText(corrected);
  await expect(page.getByRole("button", { name: "Next page", exact: true })).toBeDisabled();
});
