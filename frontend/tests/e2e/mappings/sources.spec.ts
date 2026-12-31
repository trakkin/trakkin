import type { MappingSourceResponse as MappingSource } from "#/lib/api/generated/client.ts";
import { fingerprint, state } from "#tests/e2e/mappings/fixtures.ts";
import { fallback, json, localMappingSource, mockApi } from "#tests/support/api.ts";
import { expect, expectNoHorizontalOverflow, test } from "#tests/support/app.ts";

test("mapping sources contain local mappings and user-managed Git repositories", async ({ page }) => {
  let sources: MappingSource[] = [localMappingSource];
  const longBranch = `review/${"changes".repeat(15)}`;
  let revision = fingerprint;
  let stateReads = 0;
  await mockApi(page, async (route) => {
    const request = route.request();
    const path = new URL(request.url()).pathname;
    if (path === "/api/v1/mappings/state") {
      stateReads += 1;
      return json(route, state([], revision));
    }
    if (path === "/api/v1/mappings/sources") {
      if (request.method() === "GET") return json(route, { fingerprint: revision, sources });
      const body = request.postDataJSON();
      expect(body).toEqual({
        expectedFingerprint: revision,
        displayName: "My mirror",
        url: "https://example.com/mappings.git",
        branch: "review/community",
        intervalMinutes: 75,
        enabled: true,
      });
      sources = [
        ...sources,
        {
          ...localMappingSource,
          id: "mirror",
          displayName: body.displayName,
          kind: "git",
          url: body.url,
          branch: body.branch,
          intervalMinutes: body.intervalMinutes,
          cachedRecords: "3",
        },
      ];
      revision = "created";
      return json(route, state([], revision));
    }
    if (path === "/api/v1/mappings/sources/mirror/enabled") {
      const body = request.postDataJSON();
      expect(body.expectedFingerprint).toBe(revision);
      sources = sources.map((source) => (source.id === "mirror" ? { ...source, enabled: body.enabled } : source));
      revision += "-enabled";
      return json(route, state([], revision));
    }
    if (path === "/api/v1/mappings/sources/mirror") {
      expect(request.postDataJSON().expectedFingerprint).toBe(revision);
      if (request.method() === "DELETE") sources = [localMappingSource];
      else {
        const body = request.postDataJSON();
        expect(body.branch).toBe(body.displayName === "My mirror" ? "review/community" : longBranch);
        sources = sources.map((source) =>
          source.id === "mirror"
            ? {
                ...source,
                displayName: body.displayName,
                url: body.url,
                branch: body.branch,
                intervalMinutes: body.intervalMinutes,
                enabled: body.enabled,
              }
            : source,
        );
      }
      revision += "-updated";
      return json(route, state([], revision));
    }
    if (path === "/api/v1/mappings/sources/local/export") {
      return route.fulfill({
        status: 200,
        contentType: "text/plain; charset=utf-8",
        body: "# Same work\nexample.identities://title/tt0133093 <=> example.registry://movie/603\n",
      });
    }
    if (path === "/api/v1/mappings/sources/mirror/refresh") {
      expect(request.postDataJSON()).toEqual({ expectedFingerprint: revision });
      revision += "-refresh";
      return json(route, state([], revision));
    }
    return fallback(route);
  });
  await page.goto("/mappings/sources");
  const localSection = page
    .getByRole("listitem")
    .filter({ has: page.getByRole("heading", { name: "Local", exact: true }) });
  await expect(localSection).toBeVisible();
  const empty = page.getByRole("heading", { name: "No shared mapping sources" });
  await expect(empty).toBeVisible();
  await expect(page.getByRole("list", { name: "Mapping sources" }).getByRole("listitem")).toHaveCount(1);
  await expect(page.getByRole("button", { name: "Remove Local", exact: true })).toHaveCount(0);
  await expect(page.getByRole("link", { name: "Mapping packages", exact: true })).toHaveCount(0);
  await localSection.getByRole("button", { name: "Details", exact: true }).click();
  await expect(localSection).toContainText("Application database");
  await expect(page.getByRole("button", { name: /Export/ })).toHaveCount(0);
  await page.getByRole("button", { name: "Actions for Local", exact: true }).click();
  await expect(page.getByRole("menuitem", { name: "View local changes", exact: true })).toBeVisible();
  await expect(page.getByRole("menuitem", { name: "Check for updates", exact: true })).toHaveCount(0);
  const download = page.waitForEvent("download");
  await page.getByRole("menuitem", { name: "Export mappings", exact: true }).click();
  expect((await download).suggestedFilename()).toBe("local.trk");
  const add = page.getByRole("button", { name: "Add source", exact: true }).first();
  await add.click();
  await page.getByLabel("Name", { exact: true }).fill("My mirror");
  await page.getByLabel("Git repository URL").fill("https://example.com/mappings.git");
  await page.getByText("Advanced settings", { exact: true }).click();
  await expect(page.getByLabel("Branch", { exact: true })).toHaveValue("main");
  await page.getByLabel("Branch", { exact: true }).fill("review/community");
  await page.getByLabel("Check interval (minutes)").fill("75");
  await page.getByRole("dialog").getByRole("button", { name: "Add source", exact: true }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(add).toBeFocused();
  const list = page.getByRole("list", { name: "Mapping sources" });
  const enabled = page.getByRole("switch", { name: "Use mappings from My mirror", exact: true });
  await expect(empty).toHaveCount(0);
  await enabled.click();
  await expect(enabled).not.toBeChecked();
  await page.getByRole("button", { name: "Actions for My mirror", exact: true }).click();
  await expect(page.getByRole("menuitem", { name: "Check for updates", exact: true })).toHaveAttribute(
    "aria-disabled",
    "true",
  );
  await page.keyboard.press("Escape");
  await enabled.click();
  await expect(enabled).toBeChecked();
  await page.getByRole("button", { name: "Actions for My mirror", exact: true }).click();
  await page.getByRole("menuitem", { name: "Edit source", exact: true }).click();
  await expect(page.getByLabel("Branch", { exact: true })).toHaveValue("review/community");
  await expect(page.getByLabel("Check interval (minutes)")).toHaveValue("75");
  await page.getByLabel("Branch", { exact: true }).fill(longBranch);
  await page.getByLabel("Name", { exact: true }).fill("Updated mirror");
  await page.getByLabel("Check interval (minutes)").fill("15");
  await page.getByRole("button", { name: "Save changes", exact: true }).click();
  const updated = list.getByRole("listitem", { name: "Updated mirror", exact: true });
  await updated.getByRole("button", { name: "Details", exact: true }).click();
  await expect(updated.getByText("Every 15 min")).toBeVisible();
  await page.getByRole("button", { name: "Actions for Updated mirror", exact: true }).click();
  await page.getByRole("menuitem", { name: "Edit source", exact: true }).click();
  await page.getByRole("switch", { name: "Automatic update checks" }).click();
  await expect(page.getByLabel("Check interval (minutes)")).toBeDisabled();
  await page.getByRole("button", { name: "Save changes", exact: true }).click();
  await expect(updated.getByText("Only when you ask")).toBeVisible();
  await page.getByRole("button", { name: "Actions for Updated mirror", exact: true }).click();
  await page.getByRole("menuitem", { name: "Check for updates", exact: true }).click();
  await expect(list).toContainText(longBranch);
  await expectNoHorizontalOverflow(page);
  await page.getByRole("button", { name: "Actions for Updated mirror", exact: true }).click();
  await page.getByRole("menuitem", { name: "Remove source", exact: true }).click();
  await page.getByRole("button", { name: "Cancel", exact: true }).click();
  await expect(page.getByRole("button", { name: "Actions for Updated mirror", exact: true })).toBeFocused();
  await page.getByRole("button", { name: "Actions for Updated mirror", exact: true }).click();
  await page.getByRole("menuitem", { name: "Remove source", exact: true }).click();
  await page.getByRole("button", { name: "Remove", exact: true }).click();
  await expect(list.getByRole("listitem")).toHaveCount(1);
  await expect(page.getByRole("button", { name: "Add source", exact: true }).first()).toBeFocused();
  expect(stateReads).toBe(0);
});

test("source filters preserve priority and prevent partial reorders", async ({ page }) => {
  const mirror: MappingSource = {
    ...localMappingSource,
    id: "mirror",
    priority: 1,
    displayName: "Community",
    kind: "git",
    url: "https://example.org/collection.git",
    branch: "weekly",
    lastError: "Update unavailable",
  };
  const paused = { ...mirror, id: "paused", priority: 2, displayName: "Archive", enabled: false };
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/mappings/sources")
      return json(route, { fingerprint, sources: [localMappingSource, mirror, paused] });
    return fallback(route);
  });
  await page.goto("/mappings/sources");
  const search = page.getByRole("textbox", { name: "Search sources" });
  const rows = page.getByRole("list", { name: "Mapping sources" }).getByRole("listitem");
  await search.fill("weekly");
  await expect(rows.getByRole("heading")).toHaveText(["Community", "Archive"]);
  await page.getByRole("combobox", { name: "Source status" }).click();
  await page.getByRole("option", { name: "Needs attention" }).click();
  await expect(rows).toHaveCount(1);
  await expect(rows.getByTitle("Priority 2")).toBeVisible();
  await expect(rows.getByRole("button", { name: /Reorder/ })).toHaveCount(0);
  await expect(rows.getByRole("link", { name: "Community" })).toHaveAttribute(
    "href",
    "/mappings?source=mirror&catalog=false",
  );
  await page.getByRole("button", { name: "Clear filters to reorder" }).click();
  await expect(search).toHaveValue("");
  await expect(rows.getByRole("heading")).toHaveText(["Local", "Community", "Archive"]);
  await expect(rows.getByRole("button", { name: /Reorder/ })).toHaveCount(3);
  await search.fill("unlisted");
  await expect(page.getByRole("heading", { name: "No matching sources" })).toBeVisible();
  await page.getByRole("button", { name: "Clear filters" }).click();
  await expect(rows).toHaveCount(3);
  await expectNoHorizontalOverflow(page);
});

test("source precedence persists reordering and treats editable mappings as an ordinary source", async ({ page }) => {
  const community: MappingSource = {
    ...localMappingSource,
    id: "community",
    priority: 1,
    displayName: "Community mappings",
    kind: "git",
    url: "https://example.com/community.git",
    branch: "main",
    intervalMinutes: 60,
  };
  const personal: MappingSource = { ...community, id: "personal", priority: 2, displayName: "Personal mappings" };
  let sources = [localMappingSource, community, personal];
  let revision = fingerprint;
  let stale = false;
  let orders = 0;
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/mappings/sources") return json(route, { fingerprint: revision, sources });
    if (path === "/api/v1/mappings/sources/order") {
      const body = route.request().postDataJSON();
      expect(body.expectedFingerprint).toBe(revision);
      expect([...body.sourceIds].sort((first, second) => first.localeCompare(second))).toEqual([
        "community",
        "local",
        "personal",
      ]);
      orders += 1;
      if (stale) {
        revision = "changed-elsewhere";
        return json(route, { code: "mappings_changed", message: "Mapping sources changed", fieldProblems: [] }, 409);
      }
      sources = body.sourceIds.map((id: string, priority: number) => ({
        ...sources.find((source) => source.id === id)!,
        priority,
      }));
      revision += "-ordered";
      return json(route, state([], revision));
    }
    if (path === "/api/v1/mappings/sources/local/enabled") {
      expect(route.request().postDataJSON()).toEqual({ expectedFingerprint: revision, enabled: false });
      sources = sources.map((source) => (source.id === "local" ? { ...source, enabled: false } : source));
      revision += "-disabled";
      return json(route, state([], revision));
    }
    return fallback(route);
  });
  await page.goto("/mappings/sources");
  const rows = page.getByRole("list", { name: "Mapping sources" }).getByRole("listitem");
  await expect(rows.getByRole("heading")).toHaveText(["Local", "Community mappings", "Personal mappings"]);
  await page.getByRole("button", { name: "Reorder Community mappings", exact: true }).focus();
  await page.keyboard.press("Enter");
  await expect(
    rows.filter({ has: page.getByRole("heading", { name: "Community mappings", exact: true }) }),
  ).toBeFocused();
  await page.keyboard.press("ArrowUp");
  await expect(rows.getByRole("heading")).toHaveText(["Community mappings", "Local", "Personal mappings"]);
  expect(orders).toBe(0);
  await page.keyboard.press("Enter");
  await expect.poll(() => orders).toBe(1);
  await expect(page.getByRole("button", { name: "Reorder Community mappings", exact: true })).toBeFocused();
  await page.reload();
  await expect(rows.getByRole("heading")).toHaveText(["Community mappings", "Local", "Personal mappings"]);
  await page.getByRole("button", { name: "Reorder Personal mappings", exact: true }).focus();
  await page.keyboard.press("Enter");
  await expect(
    rows.filter({ has: page.getByRole("heading", { name: "Personal mappings", exact: true }) }),
  ).toBeFocused();
  await page.keyboard.press("ArrowUp");
  await expect(rows.getByRole("heading")).toHaveText(["Community mappings", "Personal mappings", "Local"]);
  await page.keyboard.press("Escape");
  await expect(rows.getByRole("heading")).toHaveText(["Community mappings", "Local", "Personal mappings"]);
  expect(orders).toBe(1);
  await page.getByRole("switch", { name: "Use mappings from Local", exact: true }).click();
  await expect(page.getByRole("switch", { name: "Use mappings from Local", exact: true })).not.toBeChecked();
  const handle = page.getByRole("button", { name: "Reorder Personal mappings", exact: true });
  await expect(handle).toBeEnabled();
  stale = true;
  await handle.focus();
  await page.keyboard.press("Enter");
  await page.keyboard.press("ArrowUp");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("alert").filter({ hasText: "Mapping sources changed" })).toHaveText(
    "Mapping sources changed",
  );
  await expect(rows.getByRole("heading")).toHaveText(["Community mappings", "Local", "Personal mappings"]);
  expect(orders).toBe(2);
  await expectNoHorizontalOverflow(page);
});

test("source precedence can be reordered with a pointer drag and saved once on drop", async ({ page }) => {
  const remote: MappingSource = {
    ...localMappingSource,
    id: "remote",
    priority: 1,
    displayName: "Remote mappings",
    kind: "git",
    url: "https://example.com/mappings.git",
    branch: "main",
    intervalMinutes: 60,
  };
  let sources = [
    localMappingSource,
    remote,
    { ...remote, id: "personal", priority: 2, displayName: "Personal mappings" },
  ];
  let writes = 0;
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/mappings/sources") return json(route, { fingerprint, sources });
    if (path === "/api/v1/mappings/sources/order") {
      writes += 1;
      const body = route.request().postDataJSON();
      expect(body).toEqual({ expectedFingerprint: fingerprint, sourceIds: ["personal", "local", "remote"] });
      sources = body.sourceIds.map((id: string, priority: number) => ({
        ...sources.find((source) => source.id === id)!,
        priority,
      }));
      return json(route, state([]));
    }
    return fallback(route);
  });
  await page.goto("/mappings/sources");
  const rows = page.getByRole("list", { name: "Mapping sources" }).getByRole("listitem");
  await expect(rows).toHaveCount(3);
  const handle = await page.getByRole("button", { name: "Reorder Personal mappings", exact: true }).boundingBox();
  const target = await rows.first().boundingBox();
  expect(handle).not.toBeNull();
  expect(target).not.toBeNull();
  const horizontal = handle!.x + handle!.width / 2;
  const vertical = handle!.y + handle!.height / 2;
  await page.mouse.move(horizontal, vertical);
  await page.mouse.down();
  await page.mouse.move(horizontal, vertical - 10, { steps: 4 });
  await page.mouse.move(horizontal, target!.y + target!.height / 2, { steps: 20 });
  await expect(
    page
      .getByRole("list", { name: "Mapping sources" })
      .locator(":scope > li")
      .getByRole("heading", { includeHidden: true }),
  ).toHaveText(["Personal mappings", "Local", "Remote mappings"]);
  expect(writes).toBe(0);
  await page.mouse.up();
  await expect.poll(() => writes).toBe(1);
  await expect(page.getByRole("button", { name: "Reorder Personal mappings", exact: true })).toBeFocused();
  await page.reload();
  await expect(rows.getByRole("heading")).toHaveText(["Personal mappings", "Local", "Remote mappings"]);
  await expectNoHorizontalOverflow(page);
});

test("source health updates preserve cached mappings, expanded details, and unsaved drafts", async ({ page }) => {
  const now = "2030-01-02T03:04:05Z";
  let source: MappingSource = {
    ...localMappingSource,
    id: "community",
    displayName: "Community mappings",
    kind: "git",
    url: "https://example.com/community.git",
    branch: "main",
    intervalMinutes: 60,
    lastCheckedAt: now,
    lastSuccessfulCheckAt: now,
    nextCheckAt: "2030-01-02T04:04:05Z",
  };
  const waiting: MappingSource = {
    ...source,
    id: "waiting",
    displayName: "Waiting source",
    revision: null,
    cachedRecords: "0",
    lastSuccessfulCheckAt: null,
    nextCheckAt: null,
  };
  const paused: MappingSource = { ...source, id: "paused", displayName: "Paused source", enabled: false };
  await page.clock.install({ time: new Date(now) });
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/mappings/sources") {
      return json(route, { fingerprint, sources: [localMappingSource, source, waiting, paused] });
    }
    if (path === "/api/v1/mappings/sources/community/refresh") {
      source = { ...source, nextCheckAt: now };
      return json(route, state([]));
    }
    return fallback(route);
  });
  await page.goto("/mappings/sources");
  const list = page.getByRole("list", { name: "Mapping sources" });
  await expect(list.getByLabel("Up to date", { exact: true })).toBeVisible();
  await expect(list.getByLabel("Awaiting first update", { exact: true })).toBeVisible();
  await expect(list.getByLabel("Not in use", { exact: true })).toBeVisible();
  const actions = page.getByRole("button", { name: "Actions for Community mappings", exact: true });
  const check = page.getByRole("menuitem", { name: "Check for updates", exact: true });
  await actions.click();
  await check.click();
  await expect(list.getByLabel("Check scheduled", { exact: true })).toBeVisible();
  await actions.click();
  await expect(check).toHaveAttribute("aria-disabled", "true");
  await page.keyboard.press("Escape");
  source = { ...source, checkStartedAt: now };
  await page.clock.runFor(2100);
  await expect(list.getByLabel("Checking for updates", { exact: true })).toBeVisible();
  source = {
    ...source,
    checkStartedAt: null,
    lastCheckedAt: "2030-01-02T03:04:08Z",
    lastSuccessfulCheckAt: "2030-01-02T03:04:08Z",
    nextCheckAt: "2030-01-02T04:04:08Z",
  };
  await page.clock.runFor(2100);
  await expect(list.getByLabel("Up to date", { exact: true })).toBeVisible();
  await actions.click();
  await expect(check).not.toHaveAttribute("aria-disabled", "true");
  await page.keyboard.press("Escape");
  source = { ...source, lastError: "The remote repository could not be reached.", consecutiveFailures: 2 };
  await page.clock.runFor(2100);
  await expect(list.getByLabel("Update failed", { exact: true })).toBeVisible();
  await list
    .getByRole("listitem")
    .filter({ hasText: "Community mappings" })
    .getByRole("button", { name: "Details", exact: true })
    .click();
  await expect(list.getByText("Cached mappings remain available.", { exact: true })).toBeVisible();
  await expect(list.getByText("The remote repository could not be reached.", { exact: true })).toBeVisible();
  await expect(list.getByText("Next retry", { exact: true })).toBeVisible();
  await expectNoHorizontalOverflow(page);
  await actions.focus();
  await actions.press("ArrowDown");
  await expect(check).toBeFocused();
  await check.press("ArrowDown");
  const edit = page.getByRole("menuitem", { name: "Edit source", exact: true });
  await expect(edit).toBeFocused();
  await edit.press("Enter");
  await expect(page.getByLabel("Git repository URL")).toBeFocused();
  await page.getByLabel("Name", { exact: true }).fill("Unsubmitted name");
  source = { ...source, displayName: "Changed on server" };
  await page.clock.runFor(4100);
  await expect(page.getByLabel("Name", { exact: true })).toHaveValue("Unsubmitted name");
  await page.keyboard.press("Escape");
  await page.clock.runFor(2100);
  await expect(page.getByRole("heading", { name: "Changed on server", exact: true })).toBeVisible();
});

test("source editor preserves authored names and reveals invalid advanced settings", async ({ page }) => {
  let writes = 0;
  await mockApi(page, async (route) => {
    if (route.request().method() !== "GET") writes += 1;
    return fallback(route);
  });
  await page.goto("/mappings/sources");
  await page.getByRole("button", { name: "Add source", exact: true }).first().click();
  const dialog = page.getByRole("dialog");
  const repository = dialog.getByLabel("Git repository URL");
  const name = dialog.getByLabel("Name", { exact: true });
  await repository.fill("https://example.com/first.git");
  await repository.press("Tab");
  await expect(name).toHaveValue("first");
  await repository.fill("https://example.com/second.git");
  await repository.press("Tab");
  await expect(name).toHaveValue("second");
  await name.fill("Personal corrections");
  await repository.fill("https://example.com/third.git");
  await repository.press("Tab");
  await expect(name).toHaveValue("Personal corrections");
  await dialog.getByText("Advanced settings", { exact: true }).click();
  await dialog.getByLabel("Check interval (minutes)").fill("0");
  await dialog.getByText("Advanced settings", { exact: true }).click();
  await dialog.getByRole("button", { name: "Add source", exact: true }).click();
  await expect(dialog.getByLabel("Check interval (minutes)")).toBeVisible();
  await expect(dialog.getByLabel("Check interval (minutes)")).toBeFocused();
  expect(writes).toBe(0);
  await dialog.getByLabel("Check interval (minutes)").fill("30");
  await expectNoHorizontalOverflow(page);
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Add source", exact: true }).first()).toBeFocused();
});

test("source errors keep the draft and stale source writes can be retried explicitly", async ({ page }) => {
  let revision = fingerprint;
  let writes = 0;
  await mockApi(page, async (route) => {
    const request = route.request();
    const path = new URL(request.url()).pathname;
    if (path === "/api/v1/mappings/state") return json(route, state([], revision));
    if (path === "/api/v1/mappings/sources" && request.method() === "GET")
      return json(route, { fingerprint: revision, sources: [localMappingSource] });
    if (path === "/api/v1/mappings/sources" && request.method() === "POST") {
      writes += 1;
      expect(request.postDataJSON().expectedFingerprint).toBe(writes === 1 ? fingerprint : "fresh");
      expect(request.postDataJSON().branch).toBe("review/draft");
      if (writes === 1) {
        revision = "fresh";
        return json(route, { code: "mappings_changed", message: "Mapping sources changed", fieldProblems: [] }, 409);
      }
      return json(route, state([], revision));
    }
    return fallback(route);
  });
  await page.goto("/mappings/sources");
  await page.getByRole("button", { name: "Add source", exact: true }).first().click();
  await page.getByLabel("Name", { exact: true }).fill("Retained draft");
  await page.getByLabel("Git repository URL").fill("https://example.com/mappings.git");
  await page.getByText("Advanced settings", { exact: true }).click();
  await page.getByLabel("Branch", { exact: true }).fill("review/draft");
  await page.getByRole("dialog").getByRole("button", { name: "Add source", exact: true }).click();
  await expect(page.getByRole("dialog").getByRole("alert")).toHaveText("Mapping sources changed");
  await expect(page.getByLabel("Name", { exact: true })).toHaveValue("Retained draft");
  await expect(page.getByLabel("Branch", { exact: true })).toHaveValue("review/draft");
  await expect(page.getByRole("dialog").getByRole("button", { name: "Add source", exact: true })).toBeEnabled();
  await page.getByRole("dialog").getByRole("button", { name: "Add source", exact: true }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  expect(writes).toBe(2);
});

for (const action of ["edit", "remove"] as const) {
  test(`source ${action} keeps its opening fingerprint while a reload completes`, async ({ page }) => {
    await page.addInitScript(() => Object.defineProperty(document, "visibilityState", { get: () => "hidden" }));
    const reload = Promise.withResolvers<void>();
    const writes: string[] = [];
    const mirror: MappingSource = {
      ...localMappingSource,
      id: "mirror",
      displayName: "My mirror",
      kind: "git",
      url: "https://example.com/mappings.git",
      branch: "main",
      intervalMinutes: 60,
    };
    let reads = 0;
    await mockApi(page, async (route) => {
      const request = route.request();
      const path = new URL(request.url()).pathname;
      if (path === "/api/v1/mappings/sources" && request.method() === "GET") {
        reads += 1;
        if (reads === 2) await reload.promise;
        return json(route, {
          fingerprint: reads === 1 ? fingerprint : "fresh",
          sources: [localMappingSource, reads === 1 ? mirror : { ...mirror, displayName: "Changed elsewhere" }],
        });
      }
      if (path === "/api/v1/mappings/sources/mirror") {
        writes.push(request.postDataJSON().expectedFingerprint);
        return json(route, { code: "mappings_changed", message: "Mapping sources changed", fieldProblems: [] }, 409);
      }
      return fallback(route);
    });
    await page.goto("/mappings/sources");
    const actionName = action === "edit" ? "Edit source" : "Remove source";
    await expect(page.getByRole("button", { name: "Actions for My mirror", exact: true })).toBeVisible();
    await page.getByRole("button", { name: "Reload sources", exact: true }).click();
    await expect.poll(() => reads).toBe(2);
    await page.getByRole("button", { name: "Actions for My mirror", exact: true }).click();
    await page.getByRole("menuitem", { name: actionName, exact: true }).click();
    if (action === "edit") await page.getByLabel("Name", { exact: true }).fill("Retained draft");
    reload.resolve();
    await expect(page.getByRole("heading", { name: "Changed elsewhere", includeHidden: true })).toBeAttached();
    if (action === "edit") {
      await expect(page.getByLabel("Name", { exact: true })).toHaveValue("Retained draft");
      await page.getByRole("button", { name: "Save changes", exact: true }).click();
    } else {
      await page.getByRole("button", { name: "Remove", exact: true }).click();
    }
    await expect(page.getByRole(action === "edit" ? "dialog" : "alertdialog").getByRole("alert")).toHaveText(
      "Mapping sources changed",
    );
    expect(writes).toEqual([fingerprint]);
  });
}

test("an older refresh cannot undo a source change while it is being saved", async ({ page }) => {
  const reload = Promise.withResolvers<void>();
  const write = Promise.withResolvers<void>();
  const mirror: MappingSource = {
    ...localMappingSource,
    id: "mirror",
    displayName: "My mirror",
    kind: "git",
    url: "https://example.com/mappings.git",
    branch: "main",
    intervalMinutes: 60,
  };
  let reads = 0;
  await mockApi(page, async (route) => {
    const request = route.request();
    const path = new URL(request.url()).pathname;
    if (path === "/api/v1/mappings/sources") {
      reads += 1;
      const current = reads;
      if (current === 2) await reload.promise;
      return json(route, { fingerprint, sources: [localMappingSource, { ...mirror, enabled: current < 3 }] });
    }
    if (path === "/api/v1/mappings/sources/mirror/enabled") {
      expect(request.postDataJSON().enabled).toBe(false);
      await write.promise;
      return json(route, state([]));
    }
    return fallback(route);
  });
  await page.goto("/mappings/sources");
  const enabled = page.getByRole("switch", { name: "Use mappings from My mirror", exact: true });
  await expect(enabled).toBeChecked();
  await page.getByRole("button", { name: "Reload sources", exact: true }).click();
  await expect.poll(() => reads).toBe(2);
  await enabled.click();
  reload.resolve();
  await expect(enabled).not.toBeChecked();
  await expect(enabled).toBeDisabled();
  const handle = page.getByRole("button", { name: "Reorder My mirror" });
  await expect(handle).toBeDisabled();
  write.resolve();
  await expect(handle).toBeEnabled();
  await expect(enabled).toBeEnabled();
  await expect(enabled).not.toBeChecked();
});

test("failed post-write reads never pair stale source settings with a fresh fingerprint", async ({ page }) => {
  const mirror: MappingSource = {
    ...localMappingSource,
    id: "mirror",
    displayName: "My mirror",
    kind: "git",
    url: "https://example.com/mappings.git",
    branch: "main",
    intervalMinutes: 60,
  };
  let writes = 0;
  await mockApi(page, async (route) => {
    const request = route.request();
    const path = new URL(request.url()).pathname;
    if (path === "/api/v1/mappings/sources") {
      if (writes === 1)
        return json(route, { code: "internal_error", message: "Source list unavailable", fieldProblems: [] }, 503);
      return json(route, {
        fingerprint: writes === 0 ? fingerprint : "fresh",
        sources: [localMappingSource, { ...mirror, enabled: writes === 0 }],
      });
    }
    if (path === "/api/v1/mappings/sources/mirror/enabled") {
      writes += 1;
      expect(request.postDataJSON().expectedFingerprint).toBe(fingerprint);
      if (writes === 1) return json(route, state([], "fresh"));
      return json(route, { code: "mappings_changed", message: "Mapping sources changed", fieldProblems: [] }, 409);
    }
    return fallback(route);
  });
  await page.goto("/mappings/sources");
  const enabled = page.getByRole("switch", { name: "Use mappings from My mirror", exact: true });
  await enabled.click();
  await expect(page.getByRole("main").getByRole("alert")).toHaveText("Source list unavailable");
  await expect(enabled).toBeEnabled();
  await enabled.click();
  await expect(page.getByRole("main").getByRole("alert")).toHaveText("Mapping sources changed");
  await expect(enabled).not.toBeChecked();
  expect(writes).toBe(2);
});

test("a failed enable change rolls back its switch and reports the error", async ({ page }) => {
  await mockApi(page, async (route) => {
    const request = route.request();
    const path = new URL(request.url()).pathname;
    if (path === "/api/v1/mappings/state") return json(route, state([]));
    if (path === "/api/v1/mappings/sources")
      return json(route, {
        fingerprint,
        sources: [
          localMappingSource,
          {
            ...localMappingSource,
            id: "mirror",
            displayName: "My mirror",
            kind: "git",
            url: "https://example.com/mappings.git",
            branch: "main",
            intervalMinutes: 60,
          },
        ],
      });
    if (path === "/api/v1/mappings/sources/mirror/enabled")
      return json(route, { code: "internal_error", message: "Source change failed", fieldProblems: [] }, 500);
    return fallback(route);
  });
  await page.goto("/mappings/sources");
  const enabled = page.getByRole("switch", { name: "Use mappings from My mirror", exact: true });
  await enabled.click();
  await expect(page.getByRole("main").getByRole("alert")).toHaveText("Source change failed");
  await expect(enabled).toBeChecked();
  await expect(enabled).toBeEnabled();
});
