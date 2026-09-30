import type { MappingResult } from "$/lib/api/generated/client";
import { claim, corrected, fingerprint, original, state } from "$tests/e2e/mappings/fixtures";
import { fallback, json, localMappingSource, mockApi } from "$tests/support/api";
import { expect, expectNoHorizontalOverflow, test } from "$tests/support/app";

test("mapping editor uploads multi-mapping documents and reports save failures", async ({ page }) => {
  const local = claim("private", corrected, ["local"], ["#@note Reviewed"]);
  const document = local.canonicalRecord + "\nexample.library://film/2 <=>\n  example.tracker://film/2";
  let writes = 0;
  await mockApi(page, async (route) => {
    const request = route.request();
    const path = new URL(request.url()).pathname;
    if (path === "/api/v1/mappings/state") return json(route, state([local]));
    if (path === "/api/v1/mappings/sources") return json(route, { fingerprint, sources: [localMappingSource] });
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
  const save = editor.getByRole("button", { name: "Save mapping", exact: true });
  await expect(save).toBeDisabled();
  const chooser = page.waitForEvent("filechooser");
  await editor.getByRole("button", { name: "Upload file", exact: true }).press("Enter");
  await (
    await chooser
  ).setFiles({
    name: "mapping.trk",
    mimeType: "text/plain",
    buffer: Buffer.from(document),
  });
  const record = editor.getByRole("textbox", { name: "Mapping DSL" });
  await expect(record).toHaveValue(document);
  await expectNoHorizontalOverflow(page);
  await save.click();
  await expect(editor.getByRole("alert")).toHaveText("Line 4: duplicate mapping");
  await expect(record).toHaveValue(document);
  await save.click();
  await expect(editor).toHaveCount(0);
  await expect(trigger).toBeFocused();
  expect(writes).toBe(2);
  await expectNoHorizontalOverflow(page);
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
  await expect(editor.getByRole("button", { name: "Save mapping", exact: true })).toBeDisabled();
  expect(mutations).toBe(0);
  await expectNoHorizontalOverflow(page);
});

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
  await page.getByRole("button", { name: "Revert to upstream", exact: true }).click();
  await page.getByRole("button", { name: "Revert", exact: true }).click();
  await expect(page.getByRole("button", { name: "Revert to upstream", exact: true })).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Delete mapping", exact: true })).toHaveCount(0);
});

test("an empty store supports creation, editing and local deletion", async ({ page }) => {
  let items: MappingResult[] = [];
  let revision = fingerprint;
  const writes: unknown[] = [];
  await mockApi(page, async (route) => {
    const request = route.request();
    const path = new URL(request.url()).pathname;
    if (path === "/api/v1/mappings/state") return json(route, state(items, revision));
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
  await creating.getByRole("textbox", { name: "Mapping DSL" }).fill(original);
  await creating.getByRole("button", { name: "Save mapping", exact: true }).click();
  await expect(creating).toHaveCount(0);
  await expect(page).toHaveURL(/\/mappings$/);
  await page.getByRole("button", { name: "Edit mapping" }).click();
  const editing = page.getByRole("dialog", { name: "Edit mapping", exact: true });
  const record = editing.getByRole("textbox", { name: "Mapping DSL" });
  await expect(record).toHaveValue(`${original}\n`);
  await record.fill(corrected);
  await editing.getByRole("button", { name: "Save mapping", exact: true }).click();
  await expect(editing).toHaveCount(0);
  expect(writes).toEqual([
    { expectedFingerprint: fingerprint, record: `${original}\n` },
    { expectedFingerprint: "saved-1", record: `${corrected}\n`, replaces: "local" },
  ]);
  await expect(page.getByRole("list", { name: "Mapping claims" })).toContainText("movie/604");
  await page.getByRole("button", { name: "Delete mapping" }).click();
  await page.getByRole("button", { name: "Delete", exact: true }).click();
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
      items = [{ ...items[0], selectedSource: null }, claim("corrected", corrected, ["local"])];
      revision = "replaced";
      return json(route, state(items, revision));
    }
    return fallback(route);
  });
  await page.goto("/mappings");
  await page.getByRole("button", { name: "Replace mapping" }).click();
  const editor = page.getByRole("dialog", { name: "Edit mapping", exact: true });
  const dsl = editor.getByRole("textbox", { name: "Mapping DSL", exact: true });
  await expect(dsl).toHaveValue(`${original}\n`);
  await dsl.fill(corrected);
  await editor.getByRole("button", { name: "Save mapping", exact: true }).click();
  await expect(page.getByRole("list", { name: "Mapping claims" }).getByRole("listitem")).toHaveCount(2);
  await page
    .getByRole("listitem")
    .filter({ hasText: corrected })
    .getByRole("button", { name: "Delete mapping", exact: true })
    .click();
  await page.getByRole("button", { name: "Delete", exact: true }).click();
  await expect(page.getByRole("list", { name: "Mapping claims" }).getByRole("listitem")).toHaveCount(1);
  await expect(page.getByRole("list", { name: "Mapping claims" })).not.toContainText("Shadowed");
});

test("a stale write preserves the record and refreshes its revision before retrying", async ({ page }) => {
  let statusReads = 0;
  let writes = 0;
  await mockApi(page, async (route) => {
    const request = route.request();
    const path = new URL(request.url()).pathname;
    if (path === "/api/v1/mappings/state") return json(route, state([], ++statusReads === 1 ? fingerprint : "new"));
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
