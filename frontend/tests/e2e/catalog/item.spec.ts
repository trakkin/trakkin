import type { Edit } from "#/lib/api/generated/client.ts";
import { utf8Hex } from "#/lib/api/scalars.ts";
import { apiError, mockApi } from "#tests/support/api.ts";
import { expect, inspector, test } from "#tests/support/app.ts";
import { catalogEntry, catalogPage, libraryPage } from "#tests/support/catalog.ts";
import { connection, profile } from "#tests/support/connections.ts";
import { mappingResult, fingerprint, mappingPage, original } from "#tests/support/mappings.ts";
import { runDetail, runId } from "#tests/support/synchronization.ts";

test("items can be stepped through without breaking the tabs", { tag: "@mobile" }, async ({ page }) => {
  const entries = [catalogEntry("Sunrise", "first"), catalogEntry("Sunset", "second")];
  await mockApi(page, {
    "GET /connections": [connection()],
    "GET /libraries/*/items": catalogPage(entries),
    "GET /libraries/*/items/*": ({ params }) => entries.find(({ item }) => utf8Hex(item.key) === params[1])!.item,
  });
  await page.goto(libraryPage);
  await page.getByRole("button", { name: "Inspect Sunrise" }).click();
  const first = inspector(page, "Sunrise");
  const second = inspector(page, "Sunset");
  const next = page.getByRole("button", { name: "Next catalog item" });
  await first.getByRole("tab", { name: "Overview" }).press("ArrowRight");
  await expect(first.getByRole("tab", { name: "State and history" })).toBeFocused();
  await next.click();
  await expect(second).toBeVisible();
  await expect(next).toHaveAttribute("aria-disabled", "true");
  await expect(page).toHaveURL(/entry=second/);
  await page.keyboard.press("ArrowLeft");
  await expect(first).toBeVisible();
  await page.keyboard.press("ArrowRight");
  await second.getByRole("button", { name: "Close details" }).click();
  await expect(page.getByRole("button", { name: "Inspect Sunset" })).toBeFocused();
});

test("an item's mappings load when they are opened and never mix two revisions", async ({ page }) => {
  const { item, ...entry } = catalogEntry("Northstar", "movie/1");
  const queries: URLSearchParams[] = [];
  const identifier = (address: string, mapped: boolean) => ({ address, root: address, mapped });
  await mockApi(page, {
    "GET /connections": [connection()],
    "GET /libraries/*/items": catalogPage([{ item, ...entry }]),
    "GET /libraries/*/items/*": item,
    "GET /libraries/*/items/*/identifiers": {
      own: [identifier("dev.trakkin.fixture://movie/1", true)],
      alternates: [identifier("other.example://42", false)],
    },
    "GET /mappings": ({ query }) => {
      queries.push(query);
      if (query.has("cursor")) return mappingPage([mappingResult("two", "a://new <=> b://rule")], "changed");
      const nextCursor = query.get("endpoint") === "other.example://42" ? "next" : null;
      return { ...mappingPage([mappingResult("one", original)]), nextCursor };
    },
  });
  await page.goto(libraryPage);
  await page.getByRole("button", { name: "Inspect Northstar" }).click();
  const panel = inspector(page, "Northstar");
  await expect(panel.getByText("movie/1")).toBeVisible();
  expect(queries).toHaveLength(0);
  await panel.getByRole("tab", { name: "Mappings" }).click();
  await expect(panel.getByText(original, { exact: true })).toBeVisible();
  const more = panel.getByRole("button", { name: "More mappings" });
  await more.click();
  await expect(panel.getByRole("alert")).toContainText("Mappings changed while this page was loading.");
  expect(queries).toHaveLength(3);
  expect(queries[2].get("expectedFingerprint")).toBe(fingerprint);
  await expect(panel.getByText("a://new")).toHaveCount(0);
  await panel.getByRole("button", { name: "Retry" }).click();
  await expect(more).toBeVisible();
  await expect(panel.getByRole("link", { name: "New mapping" })).toHaveAttribute(
    "href",
    "/mappings?endpoint=dev.trakkin.fixture%3A%2F%2Fmovie%2F1&catalog=false&create=1",
  );
});

test("the match order saves preferred and ignored namespaces", async ({ page }) => {
  const { item, ...entry } = catalogEntry("Northstar", "movie/1");
  const namespaces = [
    { namespace: "com.imdb", items: 3 },
    { namespace: "org.themoviedb", items: 5 },
  ];
  await mockApi(page, {
    "GET /connections": [connection()],
    "GET /libraries/*/items": catalogPage([{ item, ...entry }]),
    "GET /libraries/*/items/*": item,
    "GET /libraries/*/items/*/identifiers": { own: [], alternates: [] },
    "GET /libraries/*/identifiers": { preferred: [], ignored: [], namespaces },
    "PUT /libraries/*/identifiers": ({ body }) => {
      expect(body).toEqual({ preferred: ["org.themoviedb"], ignored: ["com.imdb"] });
      return { ...body, namespaces };
    },
  });
  await page.goto(libraryPage);
  await page.getByRole("button", { name: "Inspect Northstar" }).click();
  const panel = inspector(page, "Northstar");
  await panel.getByRole("tab", { name: "Mappings" }).click();
  await panel.getByRole("button", { name: "Match order" }).click();
  const dialog = page.getByRole("dialog", { name: "Match order" });
  await dialog.getByRole("button", { name: "Prefer org.themoviedb" }).click();
  await expect(dialog.getByRole("region", { name: "Preferred namespaces" })).toContainText("org.themoviedb");
  await dialog.getByRole("switch", { name: "Match through com.imdb" }).click();
  await expect(dialog.getByRole("button", { name: "Prefer com.imdb" })).toBeDisabled();
  await dialog.getByRole("button", { name: "Save changes" }).click();
  await expect(dialog).toBeHidden();
});

test("an edit waits for its locks and links to the run that has to be reviewed", async ({ page }) => {
  const { item, ...entry } = catalogEntry("Northstar", "movie/1");
  const rating = { kind: "rating" } as const;
  item.state = { tracked: true, fields: [{ field: rating, value: { kind: "rating", value: "7.5" } }] };
  let available = false;
  await mockApi(page, {
    "GET /connections": [connection()],
    "GET /libraries/*/items": catalogPage([{ item, ...entry }]),
    "GET /libraries/*/items/*": item,
    "GET /libraries/*/profile": profile([{ field: rating, writable: true, clearable: false }]),
    "GET /libraries/*/items/*/locks": () => (available ? [] : apiError(503, "unavailable", "Locks unavailable")),
    "POST /libraries/*/items/*/edits": ({ body }) => {
      expect(body.fields).toEqual([{ field: rating, value: { kind: "rating", value: "8.5" } }]);
      return runDetail();
    },
  });
  await page.goto(libraryPage);
  await page.getByRole("button", { name: "Inspect Northstar" }).click();
  const panel = inspector(page, "Northstar");
  const state = panel.getByRole("region", { name: "Current state" }).getByText("7.5", { exact: true });
  const edit = panel.getByRole("button", { name: "Edit Rating" });
  await panel.getByRole("tab", { name: "State and history" }).click();
  await expect(panel.getByRole("alert")).toContainText("Locks unavailable");
  await expect(state).toBeVisible();
  await expect(edit).toHaveCount(0);
  available = true;
  await panel.getByRole("button", { name: "Retry" }).click();
  await edit.click();
  await panel.getByRole("textbox", { name: "Rating" }).fill("8.50");
  await panel.getByRole("button", { name: "Save changes" }).click();
  await expect(panel.getByRole("alert")).toContainText("Review your edit in Synchronization.");
  await expect(panel.getByRole("link", { name: "View run" })).toHaveAttribute("href", `/synchronization?run=${runId}`);
  await expect(state).toBeVisible();
});

test("list changes follow provider permissions and keep the selected lock", async ({ page }) => {
  const entry = catalogEntry("Northstar", "movie/1");
  const field = { kind: "membership", list: "custom:later" } as const;
  const tracked = { kind: "membership", list: "tracked" } as const;
  const membership = { field, value: { kind: "flag" as const, value: false } };
  entry.item.state = {
    tracked: true,
    fields: [
      membership,
      { field: tracked, value: { kind: "flag", value: true } },
      { field: { kind: "completed" }, value: { kind: "flag", value: true } },
    ],
  };
  const edits: Edit[] = [];
  await mockApi(page, {
    "GET /connections": [connection()],
    "GET /libraries/*/items": catalogPage([entry]),
    "GET /libraries/*/items/*": () => entry.item,
    "GET /libraries/*/profile": profile([
      { field, writable: true, clearable: false, list: { label: "Watch later", removable: true, autoConsumed: false } },
      {
        field: tracked,
        writable: true,
        clearable: false,
        list: { label: "Tracked", removable: false, autoConsumed: false },
      },
    ]),
    "GET /libraries/*/items/*/locks": () => (membership.value.value ? [{ mode: "permanent", value: membership }] : []),
    "POST /libraries/*/items/*/edits": ({ body }) => {
      edits.push(body);
      membership.value.value = body.fields[0].value.value;
      return runDetail({ run: { trigger: "edit", status: "completed" } });
    },
  });
  await page.goto(libraryPage);
  await page.getByRole("button", { name: "Inspect Northstar" }).click();
  const panel = inspector(page, "Northstar");
  await panel.getByRole("tab", { name: "State and history" }).click();
  const lists = panel.getByRole("region", { name: "Lists" });
  const add = lists.getByRole("button", { name: "Add to list Watch later" });
  const remove = lists.getByRole("button", { name: "Remove from list Watch later" });
  await expect(add).toBeVisible();
  await expect(lists.getByText("Tracked", { exact: true })).toBeVisible();
  await expect(lists.getByRole("button", { name: /Tracked/ })).toHaveCount(0);
  await expect(panel.getByRole("region", { name: "Current state" })).not.toContainText("Watch later");
  await add.press("Enter");
  const lock = lists.getByRole("combobox", { name: "Lock edit" });
  await expect(lock).toBeFocused();
  await expect(add).toBeHidden();
  await lock.click();
  await page.getByRole("option", { name: "Lock permanently" }).click();
  await lists.getByRole("button", { name: "Add to list", exact: true }).click();
  await expect(remove).toBeVisible();
  await expect(lists.getByRole("button", { name: "Release Watch later lock" })).toBeVisible();
  await remove.click();
  await lists.getByRole("button", { name: "Cancel" }).click();
  await expect(remove).toBeFocused();
  expect(edits).toEqual([{ fields: [{ field, value: { kind: "flag", value: true } }], lock: "permanent" }]);
  await remove.click();
  await lists.getByRole("button", { name: "Remove from list", exact: true }).click();
  await expect(add).toBeVisible();
  expect(edits[1]).toMatchObject({ fields: [{ field, value: { kind: "flag", value: false } }] });
});
