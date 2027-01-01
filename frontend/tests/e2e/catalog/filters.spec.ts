import type { CatalogFilter } from "#/lib/api/generated/client.ts";
import { mockApi } from "#tests/support/api.ts";
import { expect, test, type Page } from "#tests/support/app.ts";
import { catalogEntry, catalogPage, libraryPage } from "#tests/support/catalog.ts";
import { connection } from "#tests/support/connections.ts";

const fields: CatalogFilter[] = [
  {
    group: "catalog",
    name: "title",
    label: "Title",
    valueType: "text",
    options: [],
    operators: [{ name: "ct", label: "contains", arity: "one" }],
  },
  {
    group: "identifiers",
    name: "key",
    label: "Item key",
    valueType: "text",
    options: [],
    operators: [{ name: "ol", label: "matches", arity: "one" }],
  },
  {
    group: "tracking",
    name: "rating",
    label: "Rating",
    valueType: "decimal",
    options: [],
    operators: [{ name: "nn", label: "is present", arity: "none" }],
  },
  {
    group: "tracking",
    name: "completed",
    label: "Completed",
    valueType: "boolean",
    options: [
      { label: "No", value: "false" },
      { label: "Yes", value: "true" },
    ],
    operators: [{ name: "eq", label: "is", arity: "one" }],
  },
  {
    group: "metadata",
    name: "integer:year",
    label: "Release year",
    valueType: "integer",
    options: [],
    operators: [{ name: "bt", label: "between", arity: "pair" }],
  },
  {
    group: "metadata",
    name: "text:original.format",
    label: "Edition format",
    valueType: "text",
    options: [],
    operators: [
      { name: "eq", label: "is", arity: "one" },
      { name: "ni", label: "is not one of", arity: "list" },
    ],
  },
  {
    group: "tracking",
    name: "progress:chapter",
    label: "Progress (chapter)",
    valueType: "integer",
    options: [],
    operators: [{ name: "ge", label: "at least", arity: "one" }],
  },
];

async function openFilters(page: Page, search = "") {
  const queries: URLSearchParams[] = [];
  await mockApi(page, {
    "GET /connections": [connection()],
    "GET /sources/*/items/filters": fields,
    "GET /sources/*/items": ({ query }) => {
      queries.push(query);
      return catalogPage([catalogEntry("Sunrise", "1")]);
    },
  });
  await page.goto(libraryPage + search);
  const input = page.getByRole("search", { name: "Catalog search" }).locator("input[role=combobox]");
  const hints = page.getByRole("listbox", { name: "Catalog hints" });
  const add = async (...labels: string[]) => {
    await page.getByRole("button", { name: "Add filter" }).click();
    for (const name of labels) await hints.getByRole("option", { name, exact: true }).click();
  };
  const enter = async (value: string) => {
    await input.fill(value);
    await input.press("Enter");
  };
  const filter = () => JSON.parse(queries.at(-1)?.get("filter") ?? "null");
  return { input, hints, add, enter, queries, filter };
}

test(
  "keyboard hints lead through groups and fields without losing the typed title",
  { tag: "@firefox" },
  async ({ page }) => {
    const { input, hints, queries, filter } = await openFilters(page, "&q=rat");
    await input.focus();
    await hints.getByRole("option", { name: "Rating" }).click();
    await input.press("Escape");
    await expect(input).toHaveValue("rat");
    await expect(hints).toBeHidden();
    await input.clear();
    await expect(hints.getByRole("option")).toHaveCount(4);
    await input.press("ArrowDown");
    await input.press("Enter");
    await expect(hints.getByRole("option", { name: "Title" })).toBeVisible();
    await expect(hints.getByRole("option", { name: "Completed" })).toHaveCount(0);
    await input.press("Backspace");
    await expect(hints.getByRole("option")).toHaveCount(4);
    await input.press("Escape");
    await input.press("/");
    await input.pressSequentially("rat");
    await expect(hints.getByRole("option", { name: "Rating" })).toContainText("Tracking");
    await input.press("Enter");
    await input.press("ArrowUp");
    await input.press("Enter");
    await expect.poll(filter).toEqual({ match: "all", filters: [{ field: "rating", op: "nn", values: [] }] });
    expect(queries.at(-1)?.has("search")).toBe(false);
    await page.getByRole("button", { name: "Remove Rating is present" }).click();
    await expect.poll(() => queries.at(-1)?.has("filter")).toBe(false);
  },
);

test("filters combine with the title search and survive a reload", { tag: "@mobile" }, async ({ page }) => {
  const { input, add, enter, queries, filter } = await openFilters(page, "&q=Sun");
  const bar = page.getByRole("search", { name: "Catalog search" });
  const height = await bar.evaluate((element) => element.clientHeight);
  await add("Identifiers", "Item key", "matches");
  await enter("A+B & 100%_*");
  await add("Metadata", "Release year", "between");
  await enter("1990");
  await enter("2000");
  await add("Tracking", "Completed", "is", "No");
  const filters = [
    { field: "key", op: "ol", values: ["A+B & 100%_*"] },
    { field: "integer:year", op: "bt", values: ["1990", "2000"] },
    { field: "completed", op: "eq", values: ["false"] },
  ];
  await expect.poll(filter).toEqual({ match: "all", filters });
  expect(queries.at(-1)?.has("cursor")).toBe(false);
  expect(queries.at(-1)?.get("search")).toBe("Sun");
  await expect(bar).toHaveJSProperty("clientHeight", height);
  await expect(input).toBeInViewport({ ratio: 1 });
  await page.getByLabel("Combine filters").click();
  await page.getByRole("option", { name: "Match any" }).click();
  await expect.poll(filter).toEqual({ match: "any", filters });
  await page.reload();
  await expect(bar.getByRole("button", { name: "Edit Release year between 1990 and 2000" })).toBeVisible();
  await expect(bar.getByRole("button", { name: "Edit Completed is No" })).toBeVisible();
  await expect(page.getByLabel("Combine filters")).toContainText("Match any");
  await page.getByRole("button", { name: "Clear filters" }).click();
  await expect.poll(() => queries.at(-1)?.has("filter")).toBe(false);
  expect(queries.at(-1)?.get("search")).toBe("Sun");
});

test("an edited filter replaces itself and keeps the others", async ({ page }) => {
  const { add, input, enter, filter } = await openFilters(page);
  await add("Metadata", "Edition format", "is");
  await enter("Collector's edition");
  await add("Tracking", "Progress (chapter)", "at least");
  await enter("3.5");
  await expect(page.getByRole("alert")).toContainText("whole number");
  await enter("3");
  await page.getByRole("button", { name: "Edit Progress (chapter) at least 3" }).click();
  await expect(input).toHaveValue("3");
  await enter("4");
  await expect.poll(filter).toEqual({
    match: "all",
    filters: [
      { field: "text:original.format", op: "eq", values: ["Collector's edition"] },
      { field: "progress:chapter", op: "ge", values: ["4"] },
    ],
  });
});
