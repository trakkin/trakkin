import type { CheckMappingRequest, MappingEntry, MappingResult } from "#/lib/api/generated/client.ts";
import { checked, claim, corrected, fingerprint, original, state } from "#tests/e2e/mappings/fixtures.ts";
import { connection, fallback, json, localMappingSource, mockApi, source, sourceId } from "#tests/support/api.ts";
import { blockLocalStorage, expect, expectNoHorizontalOverflow, test } from "#tests/support/app.ts";
import { noArtwork } from "#tests/support/catalog.ts";
import { inspectMapping, pickEntry } from "#tests/support/mappings.ts";

test("mapping editor uploads multi-mapping documents, checks them as they change and reports save failures", async ({
  page,
}) => {
  const local = claim("private", corrected, ["local"], ["#@note Reviewed"]);
  const document = local.canonicalRecord + "\nexample.library://film/2 <=>\n  example.tracker://film/2";
  const invalidDocument = document + "\nnot a mapping";
  let writes = 0;
  await mockApi(page, async (route) => {
    const request = route.request();
    const path = new URL(request.url()).pathname;
    if (path === "/api/v1/mappings/state") return json(route, state([local]));
    if (path === "/api/v1/mappings/sources") return json(route, { fingerprint, sources: [localMappingSource] });
    if (path === "/api/v1/mappings/check") {
      const body: CheckMappingRequest = request.postDataJSON();
      if (!body.text.includes("not a mapping")) return json(route, checked(body));
      return json(route, {
        record: null,
        form: null,
        entries: {},
        diagnostics: [{ severity: "error", message: "Line 6: expected a mapping", location: null }],
      });
    }
    if (path === "/api/v1/mappings" && request.method() === "POST") {
      writes += 1;
      expect(request.postDataJSON()).toEqual({ expectedFingerprint: fingerprint, record: `${document}\n` });
      if (writes === 1) {
        return json(route, { code: "invalid_request", message: "Line 4: duplicate mapping", fieldProblems: [] }, 400);
      }
      return json(route, state([local]));
    }
    if (path === "/api/v1/mappings") return json(route, { fingerprint, items: [local], nextCursor: null });
    return fallback(route);
  });
  await page.goto("/mappings");
  const trigger = page
    .getByRole("region", { name: "Mapping filters" })
    .getByRole("button", { name: "New mapping", exact: true });
  await trigger.focus();
  await trigger.press("Enter");
  const editor = page.getByRole("dialog", { name: "New mapping", exact: true });
  await expect(editor.getByRole("button", { name: "Choose an entry" })).toHaveCount(2);
  const chooser = page.waitForEvent("filechooser");
  await editor.getByRole("button", { name: "Upload file", exact: true }).press("Enter");
  await (
    await chooser
  ).setFiles({
    name: "mapping.trk",
    mimeType: "text/plain",
    buffer: Buffer.from(invalidDocument),
  });
  const record = editor.getByRole("textbox", { name: "Mapping DSL" });
  await expect(record).toHaveValue(invalidDocument);
  await expect(editor.getByText("Line 6: expected a mapping")).toBeVisible();
  const save = editor.getByRole("button", { name: "Save mapping", exact: true });
  await expect(save).toBeDisabled();
  await expectNoHorizontalOverflow(page);
  await page.keyboard.press("Escape");
  const discard = page.getByRole("alertdialog", { name: "Discard changes?" });
  await discard.getByRole("button", { name: "Cancel" }).click();
  await expect(discard).toHaveCount(0);
  await record.fill(document);
  await save.click();
  await expect(editor.getByRole("alert")).toHaveText("Line 4: duplicate mapping");
  await expect(record).toHaveValue(document);
  await save.click();
  await expect(editor).toHaveCount(0);
  await expect(trigger).toBeFocused();
  expect(writes).toBe(2);
  await expectNoHorizontalOverflow(page);
});

test("picked references drop accidental padding but keep explicitly quoted spaces", async ({ page }) => {
  const checks: CheckMappingRequest[] = [];
  await mockApi(page, async (route) => {
    const request = route.request();
    const path = new URL(request.url()).pathname;
    if (path === "/api/v1/mappings/state") return json(route, state([]));
    if (path === "/api/v1/mappings/check") {
      checks.push(request.postDataJSON());
      return json(route, checked(request.postDataJSON()));
    }
    return fallback(route);
  });
  await page.goto("/mappings?create=1");
  const editor = page.getByRole("dialog", { name: "New mapping" });
  const choose = editor.getByRole("button", { name: "Choose an entry" }).first();
  await pickEntry(choose, "co.anilist://media/123 ");
  await pickEntry(choose, '"reader://entry/A "');
  await editor.getByRole("tab", { name: "DSL" }).click();
  await expect(editor.getByRole("textbox", { name: "Mapping DSL" })).toHaveValue(
    'co.anilist://media/123 <=> "reader://entry/A "\n',
  );
  const form = checks.findLast((check) => check.form)?.form;
  expect(form?.left.selections[0].reference).toBe("co.anilist://media/123");
  expect(form?.right.selections[0].reference).toBe("reader://entry/A ");
});

test("guided editing picks catalog entries, narrows them to positions and checks as it changes", async ({
  page,
  isMobile,
}) => {
  const show: MappingEntry = {
    reference: "example.tracker://show/1",
    title: "The Expanse",
    detail: "Shows · Fixture",
    artwork: noArtwork,
    link: null,
    parts: [
      {
        target: "episode",
        fields: [
          { name: "season", role: "segment" },
          { name: "episode", role: "ordinal" },
        ],
      },
    ],
    identifiers: [],
  };
  const searches: unknown[] = [];
  await mockApi(page, async (route) => {
    const request = route.request();
    const url = new URL(request.url());
    if (url.pathname === "/api/v1/mappings/state") return json(route, state([]));
    if (url.pathname === "/api/v1/connections") {
      const other = { ...source, id: "other", displayName: "Other Catalog" };
      return json(route, [{ ...connection, sources: [source, other] }]);
    }
    if (url.pathname === "/api/v1/mappings/entries") {
      searches.push(Object.fromEntries(url.searchParams));
      return json(route, url.searchParams.get("search") === "expanse" ? [show] : []);
    }
    if (url.pathname === "/api/v1/mappings/positions") {
      expect(Object.fromEntries(url.searchParams)).toEqual({ reference: show.reference, target: "episode" });
      return json(route, {
        rows: [1, 2].map((episode) => ({
          coordinates: { episode: String(episode) },
          context: { season: "1" },
          label: `season 1 · episode ${episode}`,
          detail: `Episode ${episode}`,
        })),
        next: null,
        complete: true,
      });
    }
    if (url.pathname === "/api/v1/mappings/check") {
      return json(route, checked(request.postDataJSON(), { [show.reference]: show }));
    }
    return fallback(route);
  });
  await page.goto("/mappings?create=1");
  const editor = page.getByRole("dialog", { name: "New mapping" });
  if (!isMobile) {
    await editor.getByRole("button", { name: "Expand" }).click();
    await expect(editor.getByRole("button", { name: "Collapse" })).toBeVisible();
  }
  const choose = editor.getByRole("button", { name: "Choose an entry" }).first();
  await choose.click();
  const picker = page.getByRole("dialog", { name: "Choose an entry" });
  await picker.getByRole("combobox", { name: "Library" }).click();
  await page.getByRole("option", { name: "Fixture Catalog \u00b7 Fixture account" }).click();
  await picker.getByRole("combobox", { name: "Search catalog" }).fill("expanse");
  await picker.getByRole("option", { name: "The Expanse" }).click();
  expect(searches).toEqual([{ search: "expanse", sourceId }]);
  await expect(editor.getByText("Shows · Fixture", { exact: true })).toBeVisible();
  await editor.getByRole("combobox", { name: "Part", exact: true }).click();
  await page.getByRole("option", { name: /^Episode/ }).click();
  const season = editor.getByRole("group", { name: "Season 1" });
  await season.getByRole("button", { name: /^season 1 . episode 1/ }).click();
  await season.getByRole("button", { name: /^season 1 . episode 2/ }).click({ modifiers: ["Shift"] });
  await expect(season.getByRole("checkbox", { name: "Season 1" })).toBeChecked();
  await pickEntry(choose, "example.registry://show/9");
  await editor.getByRole("tab", { name: "DSL" }).click();
  await expect(editor.getByRole("textbox", { name: "Mapping DSL" })).toHaveValue(
    "example.tracker://show/1 :: episode(season=1, episode=1..2) <=> example.registry://show/9\n",
  );
  await expect(editor.getByRole("button", { name: "Save mapping", exact: true })).toBeEnabled();
  await expectNoHorizontalOverflow(page);
});

test("a new mapping starts with the entry that the list is filtered to", async ({ page }) => {
  const reference = "example.registry://movie/603";
  const movie: MappingEntry = {
    reference,
    title: "The Matrix",
    detail: "Movies \u00b7 Fixture",
    artwork: noArtwork,
    link: null,
    parts: [],
    identifiers: [],
  };
  await mockApi(page, async (route) => {
    const request = route.request();
    const path = new URL(request.url()).pathname;
    if (path === "/api/v1/mappings/state") return json(route, state([]));
    if (path === "/api/v1/mappings/check") {
      return json(route, checked(request.postDataJSON(), { [reference]: movie }));
    }
    return fallback(route);
  });
  await page.goto(`/mappings?${new URLSearchParams({ endpoint: reference, create: "1" })}`);
  const editor = page.getByRole("dialog", { name: "New mapping" });
  await expect(editor.getByRole("region", { name: "Left side" })).toContainText("The Matrix");
  await expect(editor.getByRole("button", { name: "Save mapping", exact: true })).toBeDisabled();
  await pickEntry(editor.getByRole("button", { name: "Choose an entry" }), "example.tracker://film/603");
  await editor.getByRole("tab", { name: "DSL" }).click();
  await expect(editor.getByRole("textbox", { name: "Mapping DSL" })).toHaveValue(
    `${reference} <=> example.tracker://film/603\n`,
  );
});

test("oversized mapping imports fail locally without saving", async ({ page }) => {
  let mutations = 0;
  await mockApi(page, async (route) => {
    const request = route.request();
    const path = new URL(request.url()).pathname;
    if (request.method() !== "GET") {
      mutations += 1;
      return json(route, { message: "Unexpected write" }, 400);
    }
    if (path === "/api/v1/mappings/state") return json(route, state([]));
    if (path === "/api/v1/mappings/sources") return json(route, { fingerprint, sources: [localMappingSource] });
    if (path === "/api/v1/mappings") return json(route, { fingerprint, items: [], nextCursor: null });
    return fallback(route);
  });
  await page.goto("/mappings");
  await page.getByRole("button", { name: "New mapping", exact: true }).click();
  await page.locator('input[type="file"]').setInputFiles({
    name: "oversized.trk",
    mimeType: "text/plain",
    buffer: Buffer.alloc(2 * 1024 * 1024 + 1, 65),
  });
  const editor = page.getByRole("dialog", { name: "New mapping", exact: true });
  await expect(editor.getByRole("alert")).toHaveText("Mapping files must not exceed 2 MiB.");
  await expect(editor.getByRole("button", { name: "Choose an entry" })).toHaveCount(2);
  await expect(editor.getByRole("button", { name: "Save mapping", exact: true })).toBeDisabled();
  expect(mutations).toBe(0);
  await expectNoHorizontalOverflow(page);
});

test("the editor opens from a link and closes with Back when storage is blocked", async ({ page }) => {
  await blockLocalStorage(page);
  const items = [claim("original", original, ["local"])];
  await mockApi(page, async (route) => {
    const request = route.request();
    const url = new URL(request.url());
    if (url.pathname === "/api/v1/mappings/state") return json(route, state(items));
    if (url.pathname === "/api/v1/mappings/check") return json(route, checked(request.postDataJSON()));
    if (url.pathname === "/api/v1/mappings") {
      const claimId = url.searchParams.get("claimId");
      const found = claimId ? items.filter((item) => item.claimId === claimId) : items;
      return json(route, { fingerprint, items: found, nextCursor: null });
    }
    return fallback(route);
  });
  await page.goto("/mappings");
  await page.getByRole("button", { name: "New mapping", exact: true }).click();
  const creating = page.getByRole("dialog", { name: "New mapping" });
  await expect(creating).toBeVisible();
  await expect(page).toHaveURL(/\/mappings\?create=1$/);
  await page.goBack();
  await expect(creating).toHaveCount(0);
  await expect(page).toHaveURL(/\/mappings$/);
  const mapping = await inspectMapping(page, "movie/603");
  await mapping.getByRole("button", { name: "Edit mapping", exact: true }).click();
  const editing = page.getByRole("dialog", { name: "Edit mapping" });
  await expect(editing.getByText("example.registry://movie/603", { exact: true })).toBeVisible();
  await expect(page).toHaveURL(/\/mappings\?edit=original$/);
  await expect(editing.getByRole("button", { name: "Upload file" })).toHaveCount(0);
  await page.goBack();
  await expect(editing).toHaveCount(0);

  await page.goto("/mappings?edit=original");
  await expect(editing.getByText("example.identities://title/tt0133093", { exact: true })).toBeVisible();
  await editing.getByRole("button", { name: "Close mapping editor" }).click();
  await expect(editing).toHaveCount(0);
  await expect(page).toHaveURL(/\/mappings$/);

  await page.goto("/mappings?edit=missing");
  const unavailable = page.getByRole("alertdialog", { name: "Mapping unavailable" });
  await expect(unavailable).toContainText("This mapping no longer exists.");
  await unavailable.getByRole("button", { name: "Close", exact: true }).click();
  await expect(page).toHaveURL(/\/mappings$/);
});

for (const action of ["delete", "revert"] as const) {
  test(`mapping ${action} confirmation keeps its opening fingerprint while a reload completes`, async ({ page }) => {
    const reload = Promise.withResolvers<void>();
    const writes: string[] = [];
    const items = [claim("original", original, action === "delete" ? ["local"] : ["local", "mirror"])];
    let reads = 0;
    await mockApi(page, async (route) => {
      const request = route.request();
      const path = new URL(request.url()).pathname;
      if (path === "/api/v1/mappings/state") {
        reads += 1;
        if (reads === 2) await reload.promise;
        return json(route, state(items, reads === 1 ? fingerprint : "fresh"));
      }
      if (path === "/api/v1/mappings") {
        return json(route, { fingerprint: reads === 1 ? fingerprint : "fresh", items, nextCursor: null });
      }
      if (path === `/api/v1/mappings/original${action === "revert" ? "/revert" : ""}`) {
        writes.push(request.postDataJSON().expectedFingerprint);
        return json(route, { code: "mappings_changed", message: "Mappings changed", fieldProblems: [] }, 409);
      }
      return fallback(route);
    });
    await page.goto("/mappings");
    await expect(page.getByRole("list", { name: "Mapping claims" })).toBeVisible();
    await page.getByRole("button", { name: "Refresh mappings", exact: true }).click();
    await expect.poll(() => reads).toBe(2);
    const mapping = await inspectMapping(page, "movie/603");
    const actionName = action === "delete" ? "Delete" : "Revert to upstream";
    await mapping.getByRole("button", { name: actionName, exact: true }).click();
    reload.resolve();
    await expect(
      page.getByRole("button", { name: "Refresh mappings", exact: true, includeHidden: true }),
    ).toBeEnabled();
    await page
      .getByRole("alertdialog")
      .getByRole("button", { name: action === "delete" ? "Delete" : "Revert", exact: true })
      .click();
    await expect.poll(() => writes.length).toBe(1);
    expect(writes).toEqual([fingerprint]);
  });
}

test("a local decision can be explicitly reverted to its upstream record", async ({ page }) => {
  let items = [claim("original", original, ["local", "mirror"])];
  let revision = fingerprint;
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/mappings/state") return json(route, state(items, revision));
    if (path === "/api/v1/mappings") return json(route, { fingerprint: revision, items, nextCursor: null });
    if (path === "/api/v1/mappings/original/revert") {
      expect(route.request().postDataJSON()).toEqual({ expectedFingerprint: fingerprint });
      items = [claim("original", original, ["mirror"])];
      revision = "reverted";
      return json(route, state(items, revision));
    }
    return fallback(route);
  });
  await page.goto("/mappings");
  const mapping = await inspectMapping(page, "movie/603");
  await mapping.getByRole("button", { name: "Revert to upstream", exact: true }).click();
  await page.getByRole("button", { name: "Revert", exact: true }).click();
  await expect(mapping.getByRole("button", { name: "Revert to upstream", exact: true })).toHaveCount(0);
  await expect(mapping.getByRole("button", { name: "Exclude", exact: true })).toBeVisible();
  await expect(mapping.getByRole("button", { name: "Delete", exact: true })).toHaveCount(0);
});

test("an empty store supports creation, editing and local deletion", async ({ page }) => {
  let items: MappingResult[] = [];
  let revision = fingerprint;
  const writes: unknown[] = [];
  await mockApi(page, async (route) => {
    const request = route.request();
    const path = new URL(request.url()).pathname;
    if (path === "/api/v1/mappings/state") return json(route, state(items, revision));
    if (path === "/api/v1/mappings/check") return json(route, checked(request.postDataJSON()));
    if (path === "/api/v1/mappings/local" && request.method() === "DELETE") {
      expect(request.postDataJSON().expectedFingerprint).toBe(revision);
      items = [];
      return json(route, state(items, "deleted"));
    }
    if (path === "/api/v1/mappings") {
      if (request.method() === "GET") return json(route, { fingerprint: revision, items, nextCursor: null });
      const body = request.postDataJSON();
      expect(body.expectedFingerprint).toBe(revision);
      writes.push(body);
      items = [claim("local", body.record.trim(), ["local"])];
      revision = `saved-${writes.length}`;
      return json(route, state(items, revision));
    }
    return fallback(route);
  });
  await page.goto("/mappings");
  await expect(page.getByText("No mappings found", { exact: true })).toBeVisible();
  const create = page.getByRole("button", { name: "New mapping" });
  await create.click();
  const creating = page.getByRole("dialog", { name: "New mapping", exact: true });
  const choose = creating.getByRole("button", { name: "Choose an entry" }).first();
  await pickEntry(choose, "example.identities://title/tt0133093");
  await pickEntry(choose, "example.registry://movie/603");
  await creating.getByRole("button", { name: "Save mapping", exact: true }).click();
  await expect(creating).toHaveCount(0);
  await expect(page).toHaveURL(/\/mappings$/);
  const mapping = await inspectMapping(page, "movie/603");
  await mapping.getByRole("button", { name: "Edit mapping" }).click();
  const editing = page.getByRole("dialog", { name: "Edit mapping", exact: true });
  await expect(editing.getByText("example.registry://movie/603", { exact: true })).toBeVisible();
  await pickEntry(editing.getByRole("button", { name: "Change entry" }).last(), "example.registry://movie/604");
  await editing.getByRole("button", { name: "Save mapping", exact: true }).click();
  await expect(editing).toHaveCount(0);
  expect(writes).toEqual([
    { expectedFingerprint: fingerprint, record: `${original}\n` },
    { expectedFingerprint: "saved-1", record: `${corrected}\n`, replaces: "local" },
  ]);
  await expect(mapping).toContainText("example.registry://movie/604");
  await mapping.getByRole("button", { name: "Delete", exact: true }).click();
  await page.getByRole("alertdialog").getByRole("button", { name: "Delete", exact: true }).click();
  await expect(page.getByText("No mappings found", { exact: true })).toBeVisible();
  await expectNoHorizontalOverflow(page);
});

test("editing an upstream claim adds an independent higher-priority statement and deletion reveals upstream", async ({
  page,
}) => {
  let items = [claim("original", original)];
  let revision = fingerprint;
  await mockApi(page, async (route) => {
    const request = route.request();
    const path = new URL(request.url()).pathname;
    if (path === "/api/v1/mappings/state") return json(route, state(items, revision));
    if (path === "/api/v1/mappings/check") return json(route, checked(request.postDataJSON()));
    if (path === "/api/v1/mappings/corrected" && request.method() === "DELETE") {
      expect(request.postDataJSON()).toEqual({ expectedFingerprint: revision });
      items = [claim("original", original)];
      revision = "deleted";
      return json(route, state(items, revision));
    }
    if (path === "/api/v1/mappings") {
      if (request.method() === "GET") return json(route, { fingerprint: revision, items, nextCursor: null });
      expect(request.postDataJSON()).toEqual({
        expectedFingerprint: fingerprint,
        record: `${corrected}\n`,
        replaces: "original",
      });
      items = [items[0], claim("corrected", corrected, ["local"])];
      revision = "replaced";
      return json(route, state(items, revision));
    }
    return fallback(route);
  });
  await page.goto("/mappings");
  const upstream = await inspectMapping(page, "movie/603");
  await upstream.getByRole("button", { name: "Replace mapping" }).click();
  const editor = page.getByRole("dialog", { name: "Edit mapping", exact: true });
  await expect(editor.getByText("example.registry://movie/603", { exact: true })).toBeVisible();
  await editor.getByRole("tab", { name: "DSL" }).click();
  const dsl = editor.getByRole("textbox", { name: "Mapping DSL", exact: true });
  await expect(dsl).toHaveValue(`${original}\n`);
  await dsl.fill(corrected);
  await editor.getByRole("button", { name: "Save mapping", exact: true }).click();
  await expect(editor).toHaveCount(0);
  await page.keyboard.press("Escape");
  const rows = page.getByRole("list", { name: "Mapping claims" }).getByRole("listitem");
  await expect(rows).toHaveCount(2);
  const local = await inspectMapping(page, "movie/604");
  await local.getByRole("button", { name: "Delete", exact: true }).click();
  await page.getByRole("alertdialog").getByRole("button", { name: "Delete", exact: true }).click();
  await expect(rows).toHaveCount(1);
  await expect(rows).toContainText("movie/603");
});

test("a stale write preserves the record and refreshes its revision before retrying", async ({ page }) => {
  let statusReads = 0;
  let writes = 0;
  await mockApi(page, async (route) => {
    const request = route.request();
    const path = new URL(request.url()).pathname;
    if (path === "/api/v1/mappings/state") return json(route, state([], ++statusReads === 1 ? fingerprint : "new"));
    if (path === "/api/v1/mappings/check") return json(route, checked(request.postDataJSON()));
    if (path === "/api/v1/mappings") {
      if (request.method() === "GET") return json(route, { fingerprint: "new", items: [], nextCursor: null });
      writes += 1;
      if (writes === 2) {
        expect(request.postDataJSON().expectedFingerprint).toBe("new");
        return json(route, state([claim("local", original, ["local"])], "saved"));
      }
      return json(route, { code: "mappings_changed", message: "Mappings changed", fieldProblems: [] }, 409);
    }
    return fallback(route);
  });
  await page.goto("/mappings");
  await page.getByRole("button", { name: "New mapping" }).click();
  const editor = page.getByRole("dialog", { name: "New mapping", exact: true });
  await editor.getByRole("tab", { name: "DSL" }).click();
  const dsl = editor.getByRole("textbox", { name: "Mapping DSL", exact: true });
  await dsl.fill(original);
  const save = editor.getByRole("button", { name: "Save mapping", exact: true });
  await save.click();
  await expect(editor.getByRole("alert")).toHaveText("Mappings changed");
  await expect(dsl).toHaveValue(original);
  await expect.poll(() => statusReads).toBe(2);
  expect(writes).toBe(1);
  await expect(save).toBeEnabled();
  await save.click();
  await expect(editor).toHaveCount(0);
  expect(writes).toBe(2);
  await expect(page.getByRole("button", { name: "New mapping" })).toBeFocused();
});
