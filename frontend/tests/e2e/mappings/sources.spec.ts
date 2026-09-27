import type { MappingSourceResponse as MappingSource } from "$/lib/api/generated/client";
import { fingerprint, state } from "$tests/e2e/mappings/fixtures";
import { fallback, json, mappingSource, mockApi } from "$tests/support/api";
import { expect, expectNoHorizontalOverflow, test } from "$tests/support/app";

test("mapping sources are user-managed Git repositories", async ({ page }) => {
  let sources: MappingSource[] = [];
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
          ...mappingSource,
          id: "mirror",
          displayName: body.displayName,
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
      if (request.method() === "DELETE") sources = [];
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
    if (path === "/api/v1/mappings/sources/mirror/refresh") {
      expect(request.postDataJSON()).toEqual({ expectedFingerprint: revision });
      revision += "-refresh";
      return json(route, state([], revision));
    }
    return fallback(route);
  });
  await page.goto("/mappings/sources");
  const empty = page.getByRole("heading", { name: "No mapping sources" });
  await expect(empty).toBeVisible();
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
  await expect(list.getByRole("listitem")).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Add source", exact: true }).first()).toBeFocused();
  expect(stateReads).toBe(0);
});

test("source precedence persists reordering", async ({ page }) => {
  const regional: MappingSource = { ...mappingSource, id: "regional", displayName: "Regional mappings" };
  const community: MappingSource = { ...mappingSource, priority: 1 };
  const personal: MappingSource = { ...mappingSource, id: "personal", priority: 2, displayName: "Personal mappings" };
  let sources = [regional, community, personal];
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
        "personal",
        "regional",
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
    if (path === "/api/v1/mappings/sources/regional/enabled") {
      expect(route.request().postDataJSON()).toEqual({ expectedFingerprint: revision, enabled: false });
      sources = sources.map((source) => (source.id === "regional" ? { ...source, enabled: false } : source));
      revision += "-disabled";
      return json(route, state([], revision));
    }
    return fallback(route);
  });
  await page.goto("/mappings/sources");
  const rows = page.getByRole("list", { name: "Mapping sources" }).getByRole("listitem");
  await expect(rows.getByRole("heading")).toHaveText(["Regional mappings", "Community mappings", "Personal mappings"]);
  const move = async (name: string, action: string) => {
    await page.getByRole("button", { name: `Actions for ${name}`, exact: true }).click();
    await page.getByRole("menuitem", { name: action, exact: true }).click();
  };
  await move("Community mappings", "Move up");
  await expect(rows.getByRole("heading")).toHaveText(["Community mappings", "Regional mappings", "Personal mappings"]);
  await expect.poll(() => orders).toBe(1);
  await page.reload();
  await expect(rows.getByRole("heading")).toHaveText(["Community mappings", "Regional mappings", "Personal mappings"]);
  await page.getByRole("switch", { name: "Use mappings from Regional mappings", exact: true }).click();
  await expect(
    page.getByRole("switch", { name: "Use mappings from Regional mappings", exact: true }),
  ).not.toBeChecked();
  stale = true;
  await move("Regional mappings", "Move down");
  await expect(page.getByRole("alert").filter({ hasText: "Mapping sources changed" })).toHaveText(
    "Mapping sources changed",
  );
  await expect(rows.getByRole("heading")).toHaveText(["Community mappings", "Regional mappings", "Personal mappings"]);
  expect(orders).toBe(2);
  await expectNoHorizontalOverflow(page);
});

test("source health updates preserve cached mappings, expanded details, and unsaved drafts", async ({ page }) => {
  const now = "2030-01-02T03:04:05Z";
  let source: MappingSource = {
    ...mappingSource,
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
      return json(route, { fingerprint, sources: [source, waiting, paused] });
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
  await expect(page.getByRole("menuitem", { name: "Move up", exact: true })).toBeFocused();
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("ArrowDown");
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
      return json(route, { fingerprint: revision, sources: [mappingSource] });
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

test("a failed enable change rolls back its switch and reports the error", async ({ page }) => {
  await mockApi(page, async (route) => {
    const request = route.request();
    const path = new URL(request.url()).pathname;
    if (path === "/api/v1/mappings/state") return json(route, state([]));
    if (path === "/api/v1/mappings/sources")
      return json(route, {
        fingerprint,
        sources: [
          mappingSource,
          {
            ...mappingSource,
            id: "mirror",
            displayName: "My mirror",
            url: "https://example.com/mappings.git",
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
