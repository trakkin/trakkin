import type { MappingEntry, MappingResult } from "#/lib/api/generated/client.ts";
import { apiError, mockApi } from "#tests/support/api.ts";
import { blockLocalStorage, expect, test } from "#tests/support/app.ts";
import { noArtwork } from "#tests/support/catalog.ts";
import { connection, library, libraryId } from "#tests/support/connections.ts";
import {
  checked,
  claim,
  corrected,
  fingerprint,
  inspectMapping,
  mappingPage,
  original,
  pickEntry,
  state,
} from "#tests/support/mappings.ts";

function entry(reference: string, title: string, overrides: Partial<MappingEntry> = {}): MappingEntry {
  return {
    reference,
    title,
    detail: "Shows \u00b7 Fixture",
    artwork: noArtwork,
    link: null,
    parts: [],
    identifiers: [],
    ...overrides,
  };
}

test(
  "an uploaded document is checked as it changes and survives a failed save",
  { tag: "@firefox" },
  async ({ page }) => {
    const document = `#@note Reviewed\n${corrected}\nexample.library://film/2 <=>\n  example.tracker://film/2`;
    const invalid = `${document}\nnot a mapping`;
    let writes = 0;
    await mockApi(page, {
      "POST /mappings/check": ({ body }) => {
        if (body.text !== invalid) return checked(body);
        const diagnostics = [{ severity: "error", message: "Line 5: expected a mapping", location: null }];
        return { record: null, form: null, entries: {}, diagnostics };
      },
      "POST /mappings": ({ body }) => {
        expect(body).toEqual({ expectedFingerprint: fingerprint, record: `${document}\n` });
        return ++writes === 1 ? apiError(400, "invalid_request", "Line 4: duplicate mapping") : state([]);
      },
    });
    await page.goto("/mappings");
    const trigger = page.getByRole("button", { name: "New mapping", exact: true });
    await trigger.press("Enter");
    const editor = page.getByRole("dialog", { name: "New mapping", exact: true });
    const chooser = page.waitForEvent("filechooser");
    await editor.getByRole("button", { name: "Upload file", exact: true }).press("Enter");
    const file = { name: "mapping.trk", mimeType: "text/plain", buffer: Buffer.from(invalid) };
    await (await chooser).setFiles(file);
    const record = editor.getByRole("textbox", { name: "Mapping DSL" });
    const save = editor.getByRole("button", { name: "Save mapping", exact: true });
    await expect(record).toHaveValue(invalid);
    await expect(editor.getByText("Line 5: expected a mapping")).toBeVisible();
    await expect(save).toBeDisabled();
    await page.keyboard.press("Escape");
    const discard = page.getByRole("alertdialog", { name: "Discard changes?" });
    await discard.getByRole("button", { name: "Cancel" }).click();
    await record.fill(document);
    await save.click();
    await expect(editor.getByRole("alert")).toHaveText("Line 4: duplicate mapping");
    await expect(record).toHaveValue(document);
    await save.click();
    await expect(editor).toHaveCount(0);
    await expect(trigger).toBeFocused();
    expect(writes).toBe(2);
  },
);

test(
  "a mapping can be narrowed to the positions of an entry from one library",
  { tag: "@mobile" },
  async ({ page, isMobile }) => {
    const fields = [
      { name: "season", role: "segment" as const },
      { name: "episode", role: "ordinal" as const },
    ];
    const show = entry("example.tracker://show/1", "The Expanse", { parts: [{ target: "episode", fields }] });
    const searches: unknown[] = [];
    await mockApi(page, {
      "GET /connections": [
        connection({ sources: [library(), library({ id: "other", displayName: "Other Catalog" })] }),
      ],
      "GET /mappings/entries": ({ query }) => {
        searches.push(Object.fromEntries(query));
        return query.get("search") === "expanse" ? [show] : [];
      },
      "GET /mappings/positions": ({ query }) => {
        expect(Object.fromEntries(query)).toEqual({ reference: show.reference, target: "episode" });
        const rows = ["1", "2"].map((episode) => ({
          coordinates: { episode },
          context: { season: "1" },
          label: `season 1 \u00b7 episode ${episode}`,
          detail: `Episode ${episode}`,
        }));
        return { rows, next: null, complete: true };
      },
      "POST /mappings/check": ({ body }) => checked(body, { [show.reference]: show }),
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
    expect(searches).toEqual([{ search: "expanse", sourceId: libraryId }]);
    await editor.getByRole("combobox", { name: "Part", exact: true }).click();
    await page.getByRole("option", { name: /^Episode/ }).click();
    const season = editor.getByRole("group", { name: "Season 1" });
    await season.getByRole("button", { name: /episode 1/ }).click();
    await season.getByRole("button", { name: /episode 2/ }).click({ modifiers: ["Shift"] });
    await expect(season.getByRole("checkbox", { name: "Season 1" })).toBeChecked();
    await pickEntry(choose, "example.registry://show/9");
    await editor.getByRole("tab", { name: "DSL" }).click();
    await expect(editor.getByRole("textbox", { name: "Mapping DSL" })).toHaveValue(
      "example.tracker://show/1 :: episode(season=1, episode=1..2) <=> example.registry://show/9\n",
    );
    await expect(editor.getByRole("button", { name: "Save mapping", exact: true })).toBeEnabled();
  },
);

test("a new mapping starts with the entry that the list is filtered to", async ({ page }) => {
  const movie = entry("example.registry://movie/603", "The Matrix");
  await mockApi(page, {
    "POST /mappings/check": ({ body }) => checked(body, { [movie.reference]: movie }),
  });
  await page.goto(`/mappings?${new URLSearchParams({ endpoint: movie.reference, create: "1" })}`);
  const editor = page.getByRole("dialog", { name: "New mapping" });
  await expect(editor.getByRole("region", { name: "Left side" })).toContainText("The Matrix");
  await expect(editor.getByRole("button", { name: "Save mapping", exact: true })).toBeDisabled();
});

test("the editor opens from a link and closes with Back, even if storage is blocked", async ({ page }) => {
  await blockLocalStorage(page);
  const items = [claim("original", original, ["local"])];
  await mockApi(page, {
    "GET /mappings/state": state(items),
    "GET /mappings": ({ query }) => mappingPage(query.get("claimId") === "missing" ? [] : items),
  });
  await page.goto("/mappings");
  const mapping = await inspectMapping(page, "movie/603");
  await mapping.getByRole("button", { name: "Edit mapping", exact: true }).click();
  const editor = page.getByRole("dialog", { name: "Edit mapping" });
  await expect(editor.getByText("example.registry://movie/603", { exact: true })).toBeVisible();
  await expect(page).toHaveURL(/\/mappings\?edit=original$/);
  await page.reload();
  await expect(editor.getByText("example.registry://movie/603", { exact: true })).toBeVisible();
  await page.goBack();
  await expect(editor).toHaveCount(0);
  await expect(page).toHaveURL(/\/mappings$/);

  await page.goto("/mappings?edit=missing");
  const unavailable = page.getByRole("alertdialog", { name: "Mapping unavailable" });
  await expect(unavailable).toContainText("This mapping no longer exists.");
  await unavailable.getByRole("button", { name: "Close", exact: true }).click();
  await expect(page).toHaveURL(/\/mappings$/);
});

test("a local mapping can be created, edited and deleted", async ({ page }) => {
  let items: MappingResult[] = [];
  let revision = fingerprint;
  const writes: unknown[] = [];
  await mockApi(page, {
    "GET /mappings/state": () => state(items, revision),
    "GET /mappings": () => mappingPage(items, revision),
    "POST /mappings": ({ body }) => {
      writes.push(body);
      items = [claim("local", body.record.trim(), ["local"])];
      revision = `saved-${writes.length}`;
      return state(items, revision);
    },
    "DELETE /mappings/local": ({ body }) => {
      writes.push(body);
      items = [];
      return state(items, "deleted");
    },
  });
  await page.goto("/mappings");
  await page.getByRole("button", { name: "New mapping" }).click();
  const creating = page.getByRole("dialog", { name: "New mapping", exact: true });
  const choose = creating.getByRole("button", { name: "Choose an entry" }).first();
  await pickEntry(choose, "example.identities://title/tt0133093");
  await pickEntry(choose, "example.registry://movie/603");
  await creating.getByRole("button", { name: "Save mapping", exact: true }).click();
  await expect(creating).toHaveCount(0);
  const mapping = await inspectMapping(page, "movie/603");
  await mapping.getByRole("button", { name: "Edit mapping" }).click();
  const editing = page.getByRole("dialog", { name: "Edit mapping", exact: true });
  await pickEntry(editing.getByRole("button", { name: "Change entry" }).last(), "example.registry://movie/604");
  await editing.getByRole("button", { name: "Save mapping", exact: true }).click();
  await expect(editing).toHaveCount(0);
  await expect(mapping).toContainText("example.registry://movie/604");
  await mapping.getByRole("button", { name: "Delete", exact: true }).click();
  await page.getByRole("alertdialog").getByRole("button", { name: "Delete", exact: true }).click();
  await expect(page.getByText("No mappings found", { exact: true })).toBeVisible();
  expect(writes).toEqual([
    { expectedFingerprint: fingerprint, record: `${original}\n` },
    { expectedFingerprint: "saved-1", record: `${corrected}\n`, replaces: "local" },
    { expectedFingerprint: "saved-2" },
  ]);
});

test("an edited shared mapping is saved as a local one beside it", async ({ page }) => {
  let items = [claim("original", original)];
  await mockApi(page, {
    "GET /mappings/state": () => state(items),
    "GET /mappings": () => mappingPage(items),
    "POST /mappings": ({ body }) => {
      expect(body).toEqual({ expectedFingerprint: fingerprint, record: `${corrected}\n`, replaces: "original" });
      items = [...items, claim("corrected", corrected, ["local"])];
      return state(items, "replaced");
    },
  });
  await page.goto("/mappings");
  const shared = await inspectMapping(page, "movie/603");
  await expect(shared.getByRole("button", { name: "Delete", exact: true })).toHaveCount(0);
  await shared.getByRole("button", { name: "Replace mapping" }).click();
  const editor = page.getByRole("dialog", { name: "Edit mapping", exact: true });
  await editor.getByRole("tab", { name: "DSL" }).click();
  const record = editor.getByRole("textbox", { name: "Mapping DSL", exact: true });
  await expect(record).toHaveValue(`${original}\n`);
  await record.fill(corrected);
  await editor.getByRole("button", { name: "Save mapping", exact: true }).click();
  await expect(editor).toHaveCount(0);
  await page.keyboard.press("Escape");
  await expect(page.getByRole("list", { name: "Mapping claims" }).getByRole("listitem")).toHaveCount(2);
});

test("a save after someone else's change keeps the record and succeeds on the next try", async ({ page }) => {
  let revision = fingerprint;
  const writes: string[] = [];
  await mockApi(page, {
    "GET /mappings/state": () => state([], revision),
    "GET /mappings": () => mappingPage([], revision),
    "POST /mappings": ({ body }) => {
      writes.push(body.expectedFingerprint);
      if (writes.length > 1) return state([claim("local", original, ["local"])], "saved");
      revision = "new";
      return apiError(409, "mappings_changed", "Mappings changed");
    },
  });
  await page.goto("/mappings");
  await page.getByRole("button", { name: "New mapping" }).click();
  const editor = page.getByRole("dialog", { name: "New mapping", exact: true });
  await editor.getByRole("tab", { name: "DSL" }).click();
  const record = editor.getByRole("textbox", { name: "Mapping DSL", exact: true });
  const save = editor.getByRole("button", { name: "Save mapping", exact: true });
  await record.fill(original);
  await save.click();
  await expect(editor.getByRole("alert")).toHaveText("Mappings changed");
  await expect(record).toHaveValue(original);
  await save.click();
  await expect(editor).toHaveCount(0);
  expect(writes).toEqual([fingerprint, "new"]);
});
