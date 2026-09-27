import type { MappingResult } from "$/lib/api/generated/client";
import { claim, corrected, fingerprint, original, state } from "$tests/e2e/mappings/fixtures";
import { fallback, json, mappingSource, mockApi } from "$tests/support/api";
import { expect, expectNoHorizontalOverflow, test } from "$tests/support/app";

test("filters combine source, relationship and text", async ({ page }) => {
  const requests: URL[] = [];
  const items = [claim("known", original), claim("unmatched", corrected)];
  await mockApi(page, async (route) => {
    const url = new URL(route.request().url());
    if (url.pathname === "/api/v1/mappings/state") return json(route, state(items));
    if (url.pathname === "/api/v1/mappings/sources") return json(route, { fingerprint, sources: [mappingSource] });
    if (url.pathname === "/api/v1/mappings") {
      requests.push(url);
      return json(route, { fingerprint, items });
    }
    return fallback(route);
  });
  await page.goto("/mappings");
  const search = page.getByRole("textbox", { name: "Search mappings" });
  for (const [field, value] of [
    ["Source", "Community mappings"],
    ["Relationship", "Equivalence"],
  ]) {
    await page.getByRole("button", { name: field, exact: true }).click();
    await page.getByRole("option", { name: value, exact: true }).click();
  }
  await expect.poll(() => requests.at(-1)?.searchParams.get("operator")).toBe("equivalence");
  expect(requests.at(-1)?.searchParams.get("source")).toBe("community");
  await search.fill("Matrix & notes");
  await expect.poll(() => requests.at(-1)?.searchParams.get("search")).toBe("Matrix & notes");
  await page.reload();
  await expect(search).toHaveValue("Matrix & notes");
  await page.getByRole("button", { name: "Clear search" }).click();
  await expect(page).toHaveURL(/\/mappings\?source=community&operator=equivalence$/);
  await expectNoHorizontalOverflow(page);
});

test("mapping records show where they come from and which source was selected", async ({ page }) => {
  const effective = { ...claim("effective", original), selectedSource: "community" };
  const shadowed = { ...claim("shadowed", corrected, ["community", "regional"]), selectedSource: "regional" };
  const partial = claim("partial", "[a://1,a://2] <=> [b://1,b://2]", ["regional"]);
  const items = [effective, shadowed, partial];
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/mappings/state") return json(route, state(items));
    if (path === "/api/v1/mappings") return json(route, { fingerprint, items, nextCursor: null });
    if (path === "/api/v1/mappings/sources")
      return json(route, {
        fingerprint,
        sources: [mappingSource, { ...mappingSource, id: "regional", displayName: "Regional mappings", priority: 1 }],
      });
    return fallback(route);
  });
  await page.goto("/mappings");
  const rows = page.getByRole("list", { name: "Mapping claims" }).getByRole("listitem");
  await rows.nth(1).locator("summary").click();
  await expect(rows.nth(1).getByText("Selected source", { exact: true })).toBeVisible();
  await expect(rows.nth(1).getByText("Community mappings, Regional mappings", { exact: true })).toBeVisible();
  await expectNoHorizontalOverflow(page);
});

test("mapping views navigate to the pages of a source and preserve other filters", async ({ page }) => {
  const first = claim("first", corrected);
  const second = claim("second", "a://1 <=> b://1");
  const requests: URL[] = [];
  await mockApi(page, async (route) => {
    const url = new URL(route.request().url());
    if (url.pathname === "/api/v1/mappings/state") return json(route, state([first, second]));
    if (url.pathname === "/api/v1/mappings") {
      requests.push(url);
      return json(route, {
        fingerprint,
        items: [url.searchParams.has("cursor") ? second : first],
        nextCursor: url.searchParams.has("cursor") ? null : "next",
      });
    }
    return fallback(route);
  });
  await page.goto("/mappings/sources");
  await page.getByRole("link", { name: "Community mappings", exact: true }).click();
  await expect(page).toHaveURL(/\/mappings\?source=community$/);
  await expect(
    page.getByRole("navigation", { name: "Mapping views" }).getByRole("link", { name: "Records", exact: true }),
  ).toHaveAttribute("aria-current", "page");
  await expect(page.getByText(corrected, { exact: true })).toBeVisible();
  expect(requests.at(-1)?.searchParams.get("source")).toBe("community");
  await page.getByRole("button", { name: "Next page", exact: true }).click();
  await expect(page.getByText(second.canonicalStatement, { exact: true })).toBeVisible();
  expect(requests.at(-1)?.searchParams.get("source")).toBe("community");
  expect(requests.at(-1)?.searchParams.get("cursor")).toBe("next");
  await page.goto("/mappings?source=community&endpoint=a%3A%2F%2F1");
  await page.getByRole("button", { name: "Source", exact: true }).click();
  await page.getByRole("option", { name: "All sources", exact: true }).click();
  await expect(page).toHaveURL(/\/mappings\?endpoint=a%3A%2F%2F1$/);
  await expect.poll(() => requests.at(-1)?.searchParams.has("source")).toBe(false);
  expect(requests.at(-1)?.searchParams.get("endpoint")).toBe("a://1");
  await page.goto("/mappings?source=community&endpoint=a%3A%2F%2F1");
  await page.getByRole("button", { name: "Remove reference a://1", exact: true }).click();
  await expect(page).toHaveURL(/\/mappings\?source=community$/);
  await expect.poll(() => requests.at(-1)?.searchParams.has("endpoint")).toBe(false);
  expect(requests.at(-1)?.searchParams.get("source")).toBe("community");
  await page
    .getByRole("navigation", { name: "Mapping views" })
    .getByRole("link", { name: "Sources", exact: true })
    .click();
  await expect(
    page.getByRole("navigation", { name: "Mapping views" }).getByRole("link", { name: "Sources", exact: true }),
  ).toHaveAttribute("aria-current", "page");
  await expectNoHorizontalOverflow(page);
});

test("claims remain searchable and paginated", async ({ page }) => {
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
  await expect(list.getByText("Claim ID", { exact: true })).not.toBeVisible();
  await list.locator("summary").click();
  await expect(list.getByText("Claim ID", { exact: true })).toBeVisible();
  await expect(page.getByText("#@note Reviewed", { exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Next page" }).click();
  await expect(list).toContainText("movie/604");
  expect(queries.at(-1)?.searchParams.get("expectedFingerprint")).toBe(fingerprint);
  await page.getByRole("button", { name: "Previous page" }).click();
  await page.getByRole("textbox", { name: "Search mappings" }).fill("Matrix");
  await expect.poll(() => queries.at(-1)?.searchParams.get("search")).toBe("Matrix");
  expect(queries.at(-1)?.searchParams.has("cursor")).toBe(false);
  await expectNoHorizontalOverflow(page);
});

test("mapping rows show annotations and keep technical details out of the main scan", async ({ page }) => {
  const items: MappingResult[] = [
    claim("a".repeat(64), original, ["community", "mirror"], ["#@note Verified against both catalogs"]),
    claim("b".repeat(64), corrected, ["mirror"]),
    claim(
      "c".repeat(64),
      "example.tracker://anime/1 :: episode=1..26 <=> example.alternate://anime/1 :: episode=1..26",
      ["mirror"],
      ["#@note Episode boundaries need review"],
    ),
  ];
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/mappings/state") return json(route, state(items));
    if (path === "/api/v1/mappings") return json(route, { fingerprint, items, nextCursor: null });
    if (path === "/api/v1/mappings/sources") {
      return json(route, {
        fingerprint,
        sources: [
          mappingSource,
          {
            ...mappingSource,
            id: "mirror",
            displayName: "Community review and alternate editions",
            url: "https://example.com/mappings.git",
          },
        ],
      });
    }
    return fallback(route);
  });
  await page.goto("/mappings");
  const rows = page.getByRole("list", { name: "Mapping claims" }).getByRole("listitem");
  await expect(rows).toHaveCount(3);
  await expect(rows.nth(0)).toContainText("Verified against both catalogs");
  await expect(rows.nth(2)).toContainText("Episode boundaries need review");
  await expect(rows.nth(0).getByText("a".repeat(64), { exact: true })).not.toBeVisible();
  await expectNoHorizontalOverflow(page);
  await rows.nth(0).locator("summary").click();
  await expect(rows.nth(0).getByText("a".repeat(64), { exact: true })).toBeVisible();
  await expectNoHorizontalOverflow(page);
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
    if (url.pathname === "/api/v1/mappings/sources") return json(route, { fingerprint, sources: [mappingSource] });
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

test("catalog refresh reloads indicators at the same corpus revision", async ({ page }) => {
  const item = claim("item", original);
  let inCatalog = false;
  await mockApi(page, async (route) => {
    const url = new URL(route.request().url());
    if (url.pathname === "/api/v1/mappings/state") return json(route, state([item]));
    if (url.pathname === "/api/v1/mappings/sources") return json(route, { fingerprint, sources: [mappingSource] });
    if (url.pathname === "/api/v1/mappings")
      return json(route, { fingerprint, items: [{ ...item, inCatalog }], nextCursor: null });
    return fallback(route);
  });
  await page.goto("/mappings");
  const row = page.getByRole("list", { name: "Mapping claims" }).getByRole("listitem");
  await expect(row).not.toContainText("In catalog");
  inCatalog = true;
  await page.getByRole("button", { name: "Refresh mappings", exact: true }).click();
  await expect(row).toContainText("In catalog");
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
    await page.getByRole("textbox", { name: "Search mappings" }).fill("revised");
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
    if (url.pathname === "/api/v1/mappings/sources") return json(route, { fingerprint, sources: [mappingSource] });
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
