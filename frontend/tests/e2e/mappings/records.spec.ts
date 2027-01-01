import type { MappingCatalogItem } from "#/lib/api/generated/client.ts";
import { utf8Hex } from "#/lib/api/scalars.ts";
import { apiError, mockApi } from "#tests/support/api.ts";
import { expect, test } from "#tests/support/app.ts";
import { catalogEntry, noArtwork } from "#tests/support/catalog.ts";
import {
  mappingResult,
  corrected,
  fingerprint,
  gitSource,
  inspectMapping,
  localSource,
  mappingPage,
  original,
  sourceList,
  state,
} from "#tests/support/mappings.ts";

const matched: MappingCatalogItem = {
  reference: "example.registry://movie/603",
  direct: true,
  connectionId: "cinema",
  libraryId: "films",
  connectionName: "Home",
  libraryName: "Films",
  itemKey: "movie/42",
  title: "The Matrix",
  artwork: noArtwork,
};
const conflict = apiError(409, "mappings_changed", "Mappings changed");

test("a mapping shows its catalog item and the search narrows by field, reference and title", async ({ page }) => {
  const items = [
    { ...mappingResult("known", original, ["local"]), catalogItems: [matched] },
    mappingResult("unmatched", corrected, ["local"]),
  ];
  const { item } = catalogEntry(matched.title, matched.itemKey);
  item.metadata = {
    genres: { label: "Genres", values: ["Action", "Sci-Fi"].map((value) => ({ kind: "text", value })) },
    edition: { label: "", values: [{ kind: "integer", value: 0 }] },
  };
  const queries: URLSearchParams[] = [];
  let inspections = 0;
  await mockApi(page, {
    "GET /mappings/state": state(items),
    "GET /mappings": ({ query }) => {
      queries.push(query);
      return mappingPage(items);
    },
    [`GET /libraries/films/items/${utf8Hex(matched.itemKey)}`]: () => {
      inspections += 1;
      return item;
    },
  });
  await page.goto("/mappings");
  const row = page.getByRole("button", { name: "The Matrix" });
  await expect(row).toContainText("Home");
  expect(inspections).toBe(0);
  const mapping = await inspectMapping(page, "The Matrix");
  await expect(mapping).toContainText("Genres: Action, Sci-Fi");
  await expect(mapping).toContainText("edition: 0");
  await expect(mapping).toContainText("Not in your catalog");
  expect(inspections).toBe(1);
  const link = mapping.getByRole("link", { name: "Films \u00b7 Home" });
  const url = new URL((await link.getAttribute("href"))!, page.url());
  expect(url.pathname).toBe("/catalog");
  expect(url.searchParams.get("entry")).toBe("movie/42");
  expect(url.searchParams.get("library")).toBe("films");
  await page.keyboard.press("Escape");
  await expect(row).toBeFocused();

  const search = page.getByRole("search", { name: "Mappings search" });
  const input = search.getByRole("combobox");
  for (const [field, value] of [
    ["Source", "Local changes"],
    ["Relationship", "Equivalence"],
  ]) {
    await search.getByRole("button", { name: "Add filter" }).click();
    await search.getByRole("option", { name: field, exact: true }).click();
    await search.getByRole("option", { name: value, exact: true }).click();
  }
  await input.fill("/ref");
  await input.press("Enter");
  await input.fill(matched.reference);
  await input.press("Enter");
  await input.fill("Matrix & notes");
  await expect.poll(() => queries.at(-1)?.get("search")).toBe("Matrix & notes");
  expect(Object.fromEntries(queries.at(-1)!)).toMatchObject({
    endpoint: matched.reference,
    operator: "equivalence",
    source: "local",
  });
  await page.reload();
  await expect(input).toHaveValue("Matrix & notes");
  await search.getByRole("button", { name: "Clear filters" }).click();
  await expect(page).toHaveURL(/\/mappings\?q=Matrix\+%26\+notes$/);
  await search.getByRole("button", { name: "Clear mappings search" }).click();
  await expect(page).toHaveURL(/\/mappings$/);
});

test("records show their state and origin, and a deletion asks first", async ({ page }) => {
  const episodes = mappingResult("episodes", "example.tracker://show/1 <=> example.alternate://show/1", ["mirror"]);
  episodes.form.left.selections[0].target = "episode";
  episodes.form.left.selections[0].predicates = [
    { name: "season", kind: "exact", value: "1" },
    { name: "episode", kind: "range", lower: "1", upper: "26" },
  ];
  const excluded = mappingResult("excluded", corrected, ["local"], ["#@note Different editions"]);
  const items = [
    episodes,
    mappingResult("several", "[a://1,a://2] <=> [b://1,b://2]", ["local", "mirror"]),
    { ...excluded, rejected: true },
  ];
  await mockApi(page, {
    "GET /mappings/state": state(items),
    "GET /mappings": mappingPage(items),
    "GET /mapping-sources": sourceList([localSource, gitSource()]),
  });
  await page.goto("/mappings");
  const rows = page.getByRole("list", { name: "Mapping results" }).getByRole("listitem");
  await expect(rows.nth(0)).toContainText("Season 1 \u00b7 Episode 1\u201326");
  await expect(rows.nth(0)).toContainText("Valid");
  await expect(rows.nth(1)).toContainText("a://1 +1");
  await expect(rows.nth(2)).toContainText("Excluded");
  const mapping = await inspectMapping(page, "a://1 +1");
  await expect(mapping.getByRole("listitem").filter({ hasText: "In use" })).toContainText("Local changes");
  await expect(mapping.getByRole("listitem").filter({ hasText: "My mirror" })).toBeVisible();
  await page.keyboard.press("Escape");
  await inspectMapping(page, "example.registry://movie/604");
  await expect(mapping).toContainText("Different editions");
  await expect(mapping.getByRole("button", { name: "Restore mapping", exact: true })).toBeVisible();
  const remove = mapping.getByRole("button", { name: "Delete mapping", exact: true });
  await remove.click();
  const confirmation = page.getByRole("alertdialog", { name: "Delete mapping?" });
  await expect(confirmation).toHaveAccessibleDescription(corrected);
  await page.keyboard.press("Tab");
  await expect(confirmation.getByRole("button", { name: "Cancel", exact: true })).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(confirmation).toHaveCount(0);
  await expect(remove).toBeFocused();
});

test("local changes open from their source and page through with the same filter", async ({ page }) => {
  const local = mappingResult("first", corrected, ["local"]);
  const second = mappingResult("second", "a://1 <=> b://1", ["local"]);
  const queries: URLSearchParams[] = [];
  await mockApi(page, {
    "GET /mappings/state": state([local, second]),
    "GET /mappings": ({ query }) => {
      queries.push(query);
      const paged = query.has("cursor");
      return { ...state([local, second]), items: [paged ? second : local], nextCursor: paged ? null : "next" };
    },
  });
  await page.goto("/mappings/sources");
  await page.getByRole("button", { name: "Actions for Local", exact: true }).click();
  await page.getByRole("menuitem", { name: "View local changes", exact: true }).click();
  await expect(page).toHaveURL(/\/mappings\?source=local&catalog=false$/);
  const list = page.getByRole("list", { name: "Mapping results" });
  await expect(list).toContainText("movie/604");
  await page.getByRole("button", { name: "Next page", exact: true }).click();
  await expect(list).toContainText("a://1");
  await expect(page.getByLabel("Mapping records").getByRole("definition")).toHaveText(["2", "2", "0"]);
  expect(Object.fromEntries(queries.at(-1)!)).toMatchObject({
    source: "local",
    cursor: "next",
    expectedFingerprint: fingerprint,
  });
  await page.goto("/mappings?source=local&endpoint=a%3A%2F%2F1");
  await page.getByRole("button", { name: "Remove Source: Local changes", exact: true }).click();
  await expect(page).toHaveURL(/\/mappings\?endpoint=a%3A%2F%2F1$/);
  await page.getByRole("button", { name: "Remove Reference: a://1", exact: true }).click();
  await expect(page).toHaveURL(/\/mappings$/);
  await expect.poll(() => queries.at(-1)?.has("endpoint")).toBe(false);
});

test("the list starts with mappings for the catalog and can widen to all of them", async ({ page }) => {
  const items = [
    { ...mappingResult("in-catalog", original), catalogItems: [matched] },
    { ...mappingResult("elsewhere", "a://uncollected <=> b://uncollected"), rejected: true },
  ];
  await mockApi(page, {
    "GET /mappings/state": state(items),
    "GET /mappings": ({ query }) => {
      if (query.get("catalogOnly") !== "true") return mappingPage(items);
      return mappingPage(query.has("search") ? [] : [items[0]]);
    },
  });
  await page.goto("/mappings");
  const rows = page.getByRole("list", { name: "Mapping results" }).getByRole("listitem");
  const totals = page.getByLabel("Mapping records").getByRole("definition");
  const filter = page.getByRole("switch", { name: "In catalog", exact: true });
  await expect(rows).toHaveCount(1);
  await expect(totals).toHaveText(["1", "1", "0"]);
  await filter.click();
  await expect(rows).toHaveCount(2);
  await expect(totals).toHaveText(["2", "1", "1"]);
  await expect(page).toHaveURL(/\/mappings\?catalog=false$/);
  await filter.click();
  await expect(page).toHaveURL(/\/mappings$/);
  await page.getByRole("combobox", { name: "Search mappings" }).fill("uncollected");
  await page.getByRole("button", { name: "Show all mappings" }).click();
  await expect(page).toHaveURL(/\/mappings\?q=uncollected&catalog=false$/);
  await expect(rows).toHaveCount(2);
});

test("a refresh shows new catalog matches without touching an open draft", async ({ page }) => {
  const refreshed = Promise.withResolvers<void>();
  const item = mappingResult("item", original, ["local"]);
  let collected = false;
  await mockApi(page, {
    "GET /mappings/state": async () => {
      if (collected) await refreshed.promise;
      return state([item]);
    },
    "GET /mappings": () => mappingPage([{ ...item, catalogItems: collected ? [matched] : [] }]),
    "GET /libraries/*/items/*": catalogEntry(matched.title, matched.itemKey).item,
  });
  await page.goto("/mappings");
  const list = page.getByRole("list", { name: "Mapping results", includeHidden: true });
  await expect(list).toContainText("movie/603");
  collected = true;
  await page.getByRole("button", { name: "Refresh mappings", exact: true }).click();
  const mapping = await inspectMapping(page, "movie/603");
  await mapping.getByRole("button", { name: "Edit mapping", exact: true }).click();
  const editor = page.getByRole("dialog", { name: "Edit mapping", exact: true });
  await editor.getByRole("tab", { name: "DSL" }).click();
  const record = editor.getByRole("textbox", { name: "Mapping DSL", exact: true });
  await record.fill(corrected);
  refreshed.resolve();
  await expect(list).toContainText("The Matrix");
  await expect(record).toHaveValue(corrected);
});

test("a search cancels the page that is still loading for the previous one", async ({ page }) => {
  const released = Promise.withResolvers<void>();
  await mockApi(page, {
    "GET /mappings": async ({ query }) => {
      if (query.get("search") === "revised") return mappingPage([mappingResult("new", corrected)]);
      if (query.has("cursor")) await released.promise;
      return { ...mappingPage([mappingResult("first", original)]), nextCursor: "more" };
    },
  });
  await page.goto("/mappings");
  const list = page.getByRole("list", { name: "Mapping results" });
  await expect(list).toContainText("movie/603");
  const aborted = page.waitForEvent("requestfailed", (request) => request.url().includes("cursor=more"));
  await page.getByRole("button", { name: "Next page", exact: true }).click();
  await page.getByRole("combobox", { name: "Search mappings" }).fill("revised");
  await aborted;
  released.resolve();
  await expect(list).toContainText("movie/604");
  await expect(list).not.toContainText("movie/603");
});

test("a page from a changed catalog restarts the list", async ({ page }) => {
  let changed = false;
  await mockApi(page, {
    "GET /mappings": ({ query }) => {
      if (query.has("cursor")) {
        changed = true;
        return conflict;
      }
      if (changed) return mappingPage([mappingResult("fresh", corrected)]);
      return { ...mappingPage([mappingResult("first", original)]), nextCursor: "old" };
    },
  });
  await page.goto("/mappings");
  const list = page.getByRole("list", { name: "Mapping results" });
  const next = page.getByRole("button", { name: "Next page", exact: true });
  await expect(list).toContainText("movie/603");
  await next.click();
  await expect(list).toContainText("movie/604");
  await expect(next).toBeDisabled();
});

test("a deletion applies to the revision that was confirmed and can be confirmed again after a change", async ({
  page,
}) => {
  const refreshed = Promise.withResolvers<void>();
  const items = [mappingResult("original", original, ["local"])];
  const writes: unknown[] = [];
  let reads = 0;
  await mockApi(page, {
    "GET /mappings/state": async () => {
      if (++reads === 2) await refreshed.promise;
      return state(items, reads === 1 ? fingerprint : "fresh");
    },
    "GET /mappings": () => mappingPage(items, reads === 1 ? fingerprint : "fresh"),
    "DELETE /mappings/original": ({ body }) => {
      writes.push(body);
      return writes.length === 1 ? conflict : state([], "deleted");
    },
  });
  await page.goto("/mappings");
  const refresh = page.getByRole("button", { name: "Refresh mappings", exact: true, includeHidden: true });
  await expect(page.getByRole("list", { name: "Mapping results" })).toBeVisible();
  await refresh.click();
  const mapping = await inspectMapping(page, "movie/603");
  await mapping.getByRole("button", { name: "Delete mapping", exact: true }).click();
  refreshed.resolve();
  await expect(refresh).toBeEnabled();
  const confirmation = page.getByRole("alertdialog");
  const confirm = confirmation.getByRole("button", { name: "Delete mapping", exact: true });
  await confirm.click();
  await expect(confirmation).toContainText("Mappings changed");
  expect(writes).toEqual([{ expectedFingerprint: fingerprint }]);
  await confirm.click();
  await expect(confirmation).toHaveCount(0);
  expect(writes).toEqual([{ expectedFingerprint: fingerprint }, { expectedFingerprint: "fresh" }]);
});

test("a local decision can be reverted to the shared record", async ({ page }) => {
  let items = [mappingResult("original", original, ["local", "mirror"])];
  await mockApi(page, {
    "GET /mappings/state": () => state(items),
    "GET /mappings": () => mappingPage(items),
    "POST /mappings/original/revert": ({ body }) => {
      expect(body).toEqual({ expectedFingerprint: fingerprint });
      items = [mappingResult("original", original, ["mirror"])];
      return state(items, "reverted");
    },
  });
  await page.goto("/mappings");
  const mapping = await inspectMapping(page, "movie/603");
  const revert = mapping.getByRole("button", { name: "Revert mapping", exact: true });
  await revert.click();
  await page.getByRole("alertdialog").getByRole("button", { name: "Revert mapping", exact: true }).click();
  await expect(revert).toHaveCount(0);
  await expect(mapping.getByRole("button", { name: "Exclude mapping", exact: true })).toBeVisible();
  await expect(mapping.getByRole("button", { name: "Delete mapping", exact: true })).toHaveCount(0);
});
