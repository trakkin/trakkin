import type { CatalogFilter } from "#/lib/api/generated/client.ts";
import { connection, connectionId, fallback, json, mockApi, source, sourceId } from "#tests/support/api.ts";
import { expect, test, type Page } from "#tests/support/app.ts";
import { catalogEntry } from "#tests/support/catalog.ts";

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
    group: "identifiers",
    name: "reference",
    label: "Reference",
    valueType: "text",
    options: [],
    operators: [
      { name: "refIs", label: "is", arity: "one" },
      { name: "refMatches", label: "matches", arity: "one", hint: "* matches any text, ? matches one character." },
      { name: "refIn", label: "is one of", arity: "list" },
    ],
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
    name: "attribute",
    selector: "integer:year",
    label: "Release year",
    valueType: "integer",
    options: [],
    operators: [{ name: "range", label: "between", arity: "pair" }],
  },
  {
    group: "metadata",
    name: "attribute",
    selector: "text:original.format",
    label: "Edition format",
    valueType: "text",
    options: [],
    operators: [
      { name: "exact", label: "is", arity: "one" },
      { name: "notOneOf", label: "is not one of", arity: "list" },
    ],
  },
  {
    group: "tracking",
    name: "attribute",
    selector: "progress:chapter",
    label: "Progress (chapter)",
    valueType: "integer",
    options: [],
    operators: [{ name: "minimum", label: "at least", arity: "one" }],
  },
];

async function catalog(page: Page, search = "") {
  const requests: URLSearchParams[] = [];
  await mockApi(page, async (route) => {
    const url = new URL(route.request().url());
    if (url.pathname === "/api/v1/connections") return json(route, [{ ...connection, sources: [source] }]);
    if (url.pathname === `/api/v1/sources/${sourceId}/items/filters`) return json(route, fields);
    if (url.pathname !== `/api/v1/sources/${sourceId}/items`) return fallback(route);
    requests.push(url.searchParams);
    return json(route, { entries: [catalogEntry("Sunrise", "1")], nextCursor: null });
  });
  await page.goto(`/catalog?connection=${connectionId}&source=${sourceId}${search}`);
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
  const filter = () => new URLSearchParams(requests.at(-1)?.get("filter") ?? "");
  return { input, hints, add, enter, requests, filter };
}

test("keyboard hints drill into groups without submitting a title", async ({ page }) => {
  const { input, hints, requests, filter } = await catalog(page);
  await input.focus();
  await expect(hints.getByRole("option")).toHaveCount(4);
  await expect(hints.getByRole("option", { name: "Progress", exact: true })).toHaveCount(0);
  await input.press("ArrowDown");
  await input.press("Enter");
  await expect(hints.getByRole("option", { name: "Title" })).toBeVisible();
  await expect(hints.getByRole("option", { name: "Release year" })).toHaveCount(0);
  await expect(hints.getByRole("option", { name: "Completed" })).toHaveCount(0);
  await input.press("Backspace");
  await expect(hints.getByRole("option")).toHaveCount(4);
  await input.press("Escape");
  await expect(hints).toBeHidden();
  await input.press("/");
  await input.pressSequentially("rat");
  await expect(hints.getByRole("option", { name: "Rating" })).toContainText("Tracking");
  await input.press("Enter");
  await input.press("ArrowUp");
  await input.press("Enter");
  await expect.poll(() => filter().get("rating-op")).toBe("nn");
  expect(requests.every((request) => !request.has("search"))).toBe(true);
  await page.getByRole("button", { name: "Remove Rating is present" }).click();
  await expect.poll(() => requests.at(-1)?.has("filter")).toBe(false);
});

test("canceling a field suggestion leaves the title query intact", async ({ page }) => {
  const { input, hints, requests } = await catalog(page, "&q=rat");
  await input.focus();
  await hints.getByRole("option", { name: "Rating" }).click();
  await input.press("Escape");
  await expect(input).toHaveValue("rat");
  await expect(hints).toBeHidden();
  await input.press("Enter");
  await expect.poll(() => requests.at(-1)?.get("search")).toBe("rat");
  expect(requests.every((request) => !request.has("filter"))).toBe(true);
});

test("typed filters compose with title search and round-trip through the URL", async ({ page }) => {
  const { input, add, enter, requests, filter } = await catalog(page, "&q=Sun");
  const bar = page.getByRole("search", { name: "Catalog search" });
  const height = await bar.evaluate((element) => element.clientHeight);
  await add("Identifiers", "Item key", "matches");
  await enter("A+B & 100%_*");
  await add("Metadata", "Release year", "between");
  await enter("1990");
  await enter("2000");
  await add("Tracking", "Completed", "is", "No");
  await expect.poll(() => filter().get("f2.completed")).toBe("false");
  expect(requests.at(-1)?.has("cursor")).toBe(false);
  expect(requests.at(-1)?.get("search")).toBe("Sun");
  expect(filter().get("f0.key")).toBe("A+B & 100%_*");
  expect(filter().get("f0.key-op")).toBe("ol");
  expect(filter().getAll("f1.attribute")).toEqual(["integer:year", "1990", "2000"]);
  expect(filter().get("f1.attribute-op")).toBe("range");
  await expect(bar).toHaveJSProperty("clientHeight", height);
  await expect(input).toBeInViewport({ ratio: 1 });
  await page.getByLabel("Combine filters").click();
  await page.getByRole("option", { name: "Match any" }).click();
  await expect.poll(() => filter().get("gexpr")).toBe("f0|f1|f2");
  expect(filter().getAll("f1.attribute")).toEqual(["integer:year", "1990", "2000"]);
  await page.reload();
  await expect(bar.getByRole("button", { name: "Edit Release year between 1990 and 2000" })).toBeVisible();
  await expect(bar.getByRole("button", { name: "Edit Completed is No" })).toBeVisible();
  await expect(page.getByLabel("Combine filters")).toContainText("Match any");
  await page.getByRole("button", { name: "Clear filters" }).click();
  await expect.poll(() => requests.at(-1)?.has("filter")).toBe(false);
  expect(requests.at(-1)?.get("search")).toBe("Sun");
});

test("editing a filter replaces it without dropping other fields", async ({ page }) => {
  const { add, input, enter, filter } = await catalog(page);
  await add("Metadata", "Edition format", "is");
  await enter("Collector's edition");
  await add("Tracking", "Progress (chapter)", "at least");
  await enter("3.5");
  await expect(page.getByRole("alert")).toContainText("whole number");
  await enter("3");
  await page.getByRole("button", { name: "Edit Progress (chapter) at least 3" }).click();
  await expect(input).toHaveValue("3");
  await enter("4");
  await expect.poll(() => filter().getAll("f1.attribute")).toEqual(["progress:chapter", "4"]);
  expect(filter().getAll("f0.attribute")).toEqual(["text:original.format", "Collector's edition"]);
  expect(filter().get("f0.attribute-op")).toBe("exact");
});

test("reference patterns and metadata exclusion lists stay editable across reloads", async ({ page }) => {
  const { add, enter, filter, input } = await catalog(page);
  await add("Identifiers", "Reference", "matches");
  await expect(page.getByText("* matches any text, ? matches one character.", { exact: true })).toBeVisible();
  const pattern = "net.myanimelist://anime/*?";
  await enter(pattern);
  await expect.poll(() => filter().get("reference")).toBe(pattern);
  expect(filter().get("reference-op")).toBe("refMatches");
  await add("Metadata", "Edition format", "is not one of");
  const formats = String.raw`Movie, TV\, Short`;
  await enter(formats);
  await expect.poll(() => filter().getAll("f1.attribute")).toEqual(["text:original.format", "Movie", "TV, Short"]);
  expect(filter().get("f1.attribute-op")).toBe("notOneOf");
  await page.reload();
  await page.getByRole("button", { name: 'Edit Edition format is not one of Movie, "TV, Short"' }).click();
  await expect(input).toHaveValue(formats);
  await input.press("Escape");
  await page.getByRole("button", { name: `Edit Reference matches ${pattern}` }).click();
  await expect(input).toHaveValue(pattern);
  await input.press("Escape");
  await add("Identifiers", "Reference", "is one of");
  await enter("co.anilist://media/1, co.anilist://media/2");
  await expect.poll(() => filter().getAll("f0.reference")).toEqual(["co.anilist://media/1", "co.anilist://media/2"]);
  expect(filter().get("f0.reference-op")).toBe("refIn");
});
