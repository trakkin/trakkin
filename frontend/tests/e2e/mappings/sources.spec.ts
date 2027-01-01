import type { MappingSourceResponse as MappingSource } from "#/lib/api/generated/client.ts";
import { apiError, mockApi, reply } from "#tests/support/api.ts";
import { expect, test, type Page } from "#tests/support/app.ts";
import { fingerprint, gitSource, localSource, sourceList, state } from "#tests/support/mappings.ts";

const conflict = apiError(409, "mappings_changed", "Mapping sources changed");
const community = gitSource({ id: "community", displayName: "Community mappings" });
const personal = gitSource({ id: "personal", displayName: "Personal mappings", priority: 2 });

function rows(page: Page) {
  return page.getByRole("list", { name: "Mapping sources" }).getByRole("listitem");
}

async function choose(page: Page, source: string, action: string) {
  await page.getByRole("button", { name: `Actions for ${source}`, exact: true }).click();
  await page.getByRole("menuitem", { name: action, exact: true }).click();
}

test("a Git source can be added, edited and removed, and local mappings exported", async ({ page }) => {
  let sources = [localSource];
  let revision = fingerprint;
  const writes: unknown[] = [];
  const save = (body: { expectedFingerprint: string }, next: MappingSource[]) => {
    expect(body.expectedFingerprint).toBe(revision);
    writes.push(body);
    sources = next;
    revision = `saved-${writes.length}`;
    return state([], revision);
  };
  await mockApi(page, {
    "GET /mappings/sources": () => sourceList(sources, revision),
    "GET /mappings/sources/local/export": reply({ contentType: "text/plain", body: "a://1 <=> b://1\n" }),
    "POST /mappings/sources": ({ body }) => save(body, [localSource, gitSource(body)]),
    "PUT /mappings/sources/mirror": ({ body }) => save(body, [localSource, gitSource(body)]),
    "DELETE /mappings/sources/mirror": ({ body }) => save(body, [localSource]),
  });
  await page.goto("/mappings/sources");
  await expect(page.getByRole("heading", { name: "No shared mapping sources" })).toBeVisible();
  const download = page.waitForEvent("download");
  await choose(page, "Local", "Export mappings");
  expect((await download).suggestedFilename()).toBe("local.trk");

  const add = page.getByRole("button", { name: "Add source", exact: true }).first();
  const dialog = page.getByRole("dialog");
  const interval = dialog.getByLabel("Check interval (minutes)");
  await add.click();
  await dialog.getByLabel("Name", { exact: true }).fill("My mirror");
  await dialog.getByLabel("Git repository URL").fill("https://example.com/mappings.git");
  await dialog.getByText("Advanced settings", { exact: true }).click();
  await dialog.getByLabel("Branch", { exact: true }).fill("review/community");
  await interval.fill("75");
  await dialog.getByRole("button", { name: "Add source", exact: true }).click();
  await expect(dialog).toHaveCount(0);
  await expect(add).toBeFocused();

  await choose(page, "My mirror", "Edit source");
  await expect(dialog.getByLabel("Branch", { exact: true })).toHaveValue("review/community");
  await dialog.getByLabel("Name", { exact: true }).fill("Updated mirror");
  await dialog.getByRole("switch", { name: "Automatic update checks" }).click();
  await expect(interval).toBeDisabled();
  await dialog.getByRole("button", { name: "Save changes", exact: true }).click();
  const updated = rows(page).filter({ hasText: "Updated mirror" });
  await updated.getByRole("button", { name: "Details", exact: true }).click();
  await expect(updated.getByText("Only when you ask")).toBeVisible();

  const confirmation = page.getByRole("alertdialog");
  await choose(page, "Updated mirror", "Remove source");
  await confirmation.getByRole("button", { name: "Cancel", exact: true }).click();
  await expect(page.getByRole("button", { name: "Actions for Updated mirror", exact: true })).toBeFocused();
  await choose(page, "Updated mirror", "Remove source");
  await confirmation.getByRole("button", { name: "Remove source" }).click();
  await expect(rows(page)).toHaveCount(1);
  await expect(add).toBeFocused();
  const source = {
    displayName: "My mirror",
    url: "https://example.com/mappings.git",
    branch: "review/community",
    intervalMinutes: 75,
    enabled: true,
  };
  expect(writes).toEqual([
    { expectedFingerprint: fingerprint, ...source },
    { expectedFingerprint: "saved-1", ...source, displayName: "Updated mirror", intervalMinutes: null },
    { expectedFingerprint: "saved-2" },
  ]);
});

test("filtered sources show their priority but can't be reordered", async ({ page }) => {
  const failing = gitSource({ displayName: "Community", branch: "weekly", lastError: "Update unavailable" });
  const paused = { ...failing, id: "paused", priority: 2, displayName: "Archive", enabled: false };
  await mockApi(page, { "GET /mappings/sources": sourceList([localSource, failing, paused]) });
  await page.goto("/mappings/sources");
  const headings = rows(page).getByRole("heading");
  const handles = rows(page).getByRole("button", { name: /Reorder/ });
  const search = page.getByRole("textbox", { name: "Search sources" });
  await search.fill("weekly");
  await expect(headings).toHaveText(["Community", "Archive"]);
  await page.getByRole("combobox", { name: "Source status" }).click();
  await page.getByRole("option", { name: "Needs attention" }).click();
  await expect(rows(page)).toHaveCount(1);
  await expect(rows(page).getByTitle("Priority 2")).toBeVisible();
  await expect(handles).toHaveCount(0);
  await page.getByRole("button", { name: "Clear filters to reorder" }).click();
  await expect(headings).toHaveText(["Local", "Community", "Archive"]);
  await expect(handles).toHaveCount(3);
  await search.fill("unlisted");
  await expect(page.getByRole("heading", { name: "No matching sources" })).toBeVisible();
});

test("the order changes from the keyboard, is saved once and returns after a conflict", async ({ page }) => {
  let sources = [localSource, community, personal];
  let conflicting = false;
  const orders: string[][] = [];
  await mockApi(page, {
    "GET /mappings/sources": () => sourceList(sources),
    "PUT /mappings/sources/order": ({ body }) => {
      expect(body.expectedFingerprint).toBe(fingerprint);
      orders.push(body.sourceIds);
      if (conflicting) return conflict;
      sources = body.sourceIds.map((id: string) => sources.find((source) => source.id === id)!);
      return state([]);
    },
  });
  await page.goto("/mappings/sources");
  const headings = rows(page).getByRole("heading");
  const handle = (name: string) => page.getByRole("button", { name: `Reorder ${name}`, exact: true });
  await handle("Community mappings").press("Enter");
  await page.keyboard.press("ArrowUp");
  await expect(headings).toHaveText(["Community mappings", "Local", "Personal mappings"]);
  expect(orders).toEqual([]);
  await page.keyboard.press("Enter");
  await expect.poll(() => orders).toEqual([["community", "local", "personal"]]);
  await expect(handle("Community mappings")).toBeFocused();

  await handle("Personal mappings").press("Enter");
  await page.keyboard.press("ArrowUp");
  await expect(headings).toHaveText(["Community mappings", "Personal mappings", "Local"]);
  await page.keyboard.press("Escape");
  await expect(headings).toHaveText(["Community mappings", "Local", "Personal mappings"]);
  expect(orders).toHaveLength(1);

  conflicting = true;
  await handle("Personal mappings").press("Enter");
  await page.keyboard.press("ArrowUp");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("alert").filter({ hasText: "Mapping sources changed" })).toBeVisible();
  await expect(headings).toHaveText(["Community mappings", "Local", "Personal mappings"]);
  expect(orders).toHaveLength(2);
});

test("a dragged source is saved once, when it is dropped", { tag: "@firefox" }, async ({ page }) => {
  let sources = [localSource, community, personal];
  const orders: string[][] = [];
  await mockApi(page, {
    "GET /mappings/sources": () => sourceList(sources),
    "PUT /mappings/sources/order": ({ body }) => {
      orders.push(body.sourceIds);
      sources = body.sourceIds.map((id: string) => sources.find((source) => source.id === id)!);
      return state([]);
    },
  });
  await page.goto("/mappings/sources");
  await expect(rows(page)).toHaveCount(3);
  const handle = page.getByRole("button", { name: "Reorder Personal mappings", exact: true });
  const origin = (await handle.boundingBox())!;
  const target = (await rows(page).first().boundingBox())!;
  const x = origin.x + origin.width / 2;
  const y = origin.y + origin.height / 2;
  await page.mouse.move(x, y);
  await page.mouse.down();
  await page.mouse.move(x, y - 10, { steps: 4 });
  await page.mouse.move(x, target.y + target.height / 2, { steps: 20 });
  const headings = page.getByRole("list", { name: "Mapping sources" }).locator(":scope > li");
  await expect(headings.getByRole("heading", { includeHidden: true })).toHaveText([
    "Personal mappings",
    "Local",
    "Community mappings",
  ]);
  expect(orders).toEqual([]);
  await page.mouse.up();
  await expect.poll(() => orders).toEqual([["personal", "local", "community"]]);
  await expect(handle).toBeFocused();
});

test("a source's health updates by itself without touching an open draft", async ({ page }) => {
  const now = "2030-01-02T03:04:05Z";
  await page.clock.install({ time: new Date(now) });
  let source = gitSource({ lastCheckedAt: now, lastSuccessfulCheckAt: now, nextCheckAt: "2030-01-02T04:04:05Z" });
  const waiting = gitSource({ id: "waiting", displayName: "Waiting source", revision: null, cachedRecords: "0" });
  await mockApi(page, {
    "GET /mappings/sources": () => sourceList([localSource, source, waiting]),
    "POST /mappings/sources/mirror/refresh": () => {
      source = { ...source, nextCheckAt: now };
      return state([]);
    },
  });
  await page.goto("/mappings/sources");
  const list = page.getByRole("list", { name: "Mapping sources" });
  const actions = page.getByRole("button", { name: "Actions for My mirror", exact: true });
  const check = page.getByRole("menuitem", { name: "Check for updates", exact: true });
  await expect(list.getByLabel("Up to date", { exact: true })).toBeVisible();
  await expect(list.getByLabel("Awaiting first update", { exact: true })).toBeVisible();
  await actions.click();
  await check.click();
  await expect(list.getByLabel("Check scheduled", { exact: true })).toBeVisible();
  await actions.click();
  await expect(check).toHaveAttribute("aria-disabled", "true");
  await page.keyboard.press("Escape");
  source = { ...source, nextCheckAt: null, lastError: "The repository could not be reached.", consecutiveFailures: 2 };
  await page.clock.runFor(2_100);
  await expect(list.getByLabel("Update failed", { exact: true })).toBeVisible();
  await rows(page).nth(1).getByRole("button", { name: "Details", exact: true }).click();
  await expect(list.getByText("Cached mappings remain available.", { exact: true })).toBeVisible();
  await expect(list.getByText("The repository could not be reached.", { exact: true })).toBeVisible();

  await choose(page, "My mirror", "Edit source");
  const name = page.getByLabel("Name", { exact: true });
  await name.fill("Unsubmitted name");
  source = { ...source, displayName: "Changed on server" };
  await page.clock.runFor(4_100);
  await expect(name).toHaveValue("Unsubmitted name");
  await page.keyboard.press("Escape");
  await page.clock.runFor(2_100);
  await expect(page.getByRole("heading", { name: "Changed on server", exact: true })).toBeVisible();
});

test("the source editor suggests a name until one is typed and reveals invalid settings", async ({ page }) => {
  await mockApi(page);
  await page.goto("/mappings/sources");
  const add = page.getByRole("button", { name: "Add source", exact: true }).first();
  await add.click();
  const dialog = page.getByRole("dialog");
  const repository = dialog.getByLabel("Git repository URL");
  const name = dialog.getByLabel("Name", { exact: true });
  const interval = dialog.getByLabel("Check interval (minutes)");
  const advanced = dialog.getByText("Advanced settings", { exact: true });
  for (const suggestion of ["first", "second"]) {
    await repository.fill(`https://example.com/${suggestion}.git`);
    await repository.press("Tab");
    await expect(name).toHaveValue(suggestion);
  }
  await name.fill("Personal corrections");
  await repository.fill("https://example.com/third.git");
  await repository.press("Tab");
  await expect(name).toHaveValue("Personal corrections");
  await advanced.click();
  await interval.fill("0");
  await advanced.click();
  await expect(interval).toBeHidden();
  await dialog.getByRole("button", { name: "Add source", exact: true }).click();
  await expect(interval).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  await expect(add).toBeFocused();
});

test("a new source that meets someone else's change keeps its draft and can be saved again", async ({ page }) => {
  let revision = fingerprint;
  const writes: unknown[] = [];
  await mockApi(page, {
    "GET /mappings/sources": () => sourceList([localSource], revision),
    "POST /mappings/sources": ({ body }) => {
      writes.push([body.expectedFingerprint, body.displayName]);
      if (writes.length > 1) return state([], revision);
      revision = "fresh";
      return conflict;
    },
  });
  await page.goto("/mappings/sources");
  await page.getByRole("button", { name: "Add source", exact: true }).first().click();
  const dialog = page.getByRole("dialog");
  const submit = dialog.getByRole("button", { name: "Add source", exact: true });
  await dialog.getByLabel("Name", { exact: true }).fill("Retained draft");
  await dialog.getByLabel("Git repository URL").fill("https://example.com/mappings.git");
  await submit.click();
  await expect(dialog.getByRole("alert")).toHaveText("Mapping sources changed");
  await expect(dialog.getByLabel("Name", { exact: true })).toHaveValue("Retained draft");
  await submit.click();
  await expect(dialog).toHaveCount(0);
  expect(writes).toEqual([
    [fingerprint, "Retained draft"],
    ["fresh", "Retained draft"],
  ]);
});

for (const action of ["edit", "remove"] as const) {
  test(`a source ${action} applies to the revision that was opened, not to a later one`, async ({ page }) => {
    await page.addInitScript(() => Object.defineProperty(document, "visibilityState", { get: () => "hidden" }));
    const reloaded = Promise.withResolvers<void>();
    const writes: string[] = [];
    let reads = 0;
    const write = ({ body }: { body: { expectedFingerprint: string } }) => {
      writes.push(body.expectedFingerprint);
      return conflict;
    };
    await mockApi(page, {
      "GET /mappings/sources": async () => {
        if (++reads === 1) return sourceList([localSource, gitSource()]);
        await reloaded.promise;
        return sourceList([localSource, gitSource({ displayName: "Changed elsewhere" })], "fresh");
      },
      "PUT /mappings/sources/mirror": write,
      "DELETE /mappings/sources/mirror": write,
    });
    await page.goto("/mappings/sources");
    await expect(rows(page)).toHaveCount(2);
    await page.getByRole("button", { name: "Refresh sources", exact: true }).click();
    await choose(page, "My mirror", action === "edit" ? "Edit source" : "Remove source");
    const dialog = page.getByRole(action === "edit" ? "dialog" : "alertdialog");
    if (action === "edit") await dialog.getByLabel("Name", { exact: true }).fill("Retained draft");
    reloaded.resolve();
    await expect(page.getByRole("heading", { name: "Changed elsewhere", includeHidden: true })).toBeAttached();
    if (action === "edit") await expect(dialog.getByLabel("Name", { exact: true })).toHaveValue("Retained draft");
    await dialog
      .getByRole("button", { name: action === "edit" ? "Save changes" : "Remove source", exact: true })
      .click();
    await expect(dialog.getByRole("alert")).toHaveText("Mapping sources changed");
    expect(writes).toEqual([fingerprint]);
  });
}

test("a source switch returns after a failure and an older refresh can't undo it", async ({ page }) => {
  await page.addInitScript(() => Object.defineProperty(document, "visibilityState", { get: () => "hidden" }));
  const reloaded = Promise.withResolvers<void>();
  const saved = Promise.withResolvers<void>();
  let writes = 0;
  let reads = 0;
  let current = true;
  await mockApi(page, {
    "GET /mappings/sources": async () => {
      const enabled = current;
      if (++reads === 2) await reloaded.promise;
      return sourceList([localSource, gitSource({ enabled })]);
    },
    "POST /mappings/sources/mirror/enabled": async ({ body }) => {
      expect(body).toEqual({ enabled: false, expectedFingerprint: fingerprint });
      if (++writes === 1) return apiError(500, "internal_error", "Source change failed");
      await saved.promise;
      current = false;
      return state([]);
    },
  });
  await page.goto("/mappings/sources");
  const enabled = page.getByRole("switch", { name: "Use mappings from My mirror", exact: true });
  const handle = page.getByRole("button", { name: "Reorder My mirror" });
  await enabled.click();
  await expect(page.getByRole("main").getByRole("alert")).toHaveText("Source change failed");
  await expect(enabled).toBeChecked();

  await page.getByRole("button", { name: "Refresh sources", exact: true }).click();
  await expect.poll(() => reads).toBe(2);
  await enabled.click();
  reloaded.resolve();
  await expect(enabled).not.toBeChecked();
  await expect(handle).toBeDisabled();
  saved.resolve();
  await expect(handle).toBeEnabled();
  await expect(enabled).not.toBeChecked();
});

test("a failed reload never pairs old sources with a new revision", async ({ page }) => {
  let writes = 0;
  await mockApi(page, {
    "GET /mappings/sources": () => {
      if (writes === 1) return apiError(503, "internal_error", "Source list unavailable");
      return sourceList([localSource, gitSource({ enabled: !writes })], writes ? "fresh" : fingerprint);
    },
    "POST /mappings/sources/mirror/enabled": ({ body }) => {
      expect(body.expectedFingerprint).toBe(fingerprint);
      return ++writes === 1 ? state([], "fresh") : conflict;
    },
  });
  await page.goto("/mappings/sources");
  const enabled = page.getByRole("switch", { name: "Use mappings from My mirror", exact: true });
  await enabled.click();
  await expect(page.getByRole("main").getByRole("alert")).toHaveText("Source list unavailable");
  await enabled.click();
  await expect(page.getByRole("main").getByRole("alert")).toHaveText("Mapping sources changed");
  await expect(enabled).not.toBeChecked();
  expect(writes).toBe(2);
});
