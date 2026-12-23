import { utf8Hex } from "#/lib/api/scalars.ts";
import { connection, fallback, json, mockApi, source, sourceId } from "#tests/support/api.ts";
import { expect, test } from "#tests/support/app.ts";
import { catalogEntry, catalogPage } from "#tests/support/catalog.ts";

test("quick jump opens editors from the sidebar and keyboard, and returns focus on escape", async ({ page }) => {
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/connections") return json(route, []);
    if (path === "/api/v1/mappings/state")
      return json(route, { fingerprint: "abc", records: "0", active: "0", rejected: "0" });
    if (path === "/api/v1/mappings") return json(route, { fingerprint: "abc", items: [] });
    return fallback(route);
  });
  await page.goto("/activity");
  const trigger = page.getByRole("button", { name: "Quick jump", exact: true });
  await trigger.click();
  const dialog = page.getByRole("dialog", { name: "Quick jump" });
  const input = dialog.getByRole("combobox");
  await expect(input).toBeFocused();
  await input.fill("nonexistent");
  await expect(dialog.getByText("No results")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  await expect(trigger).toBeFocused();
  await page.keyboard.press("Control+k");
  await input.fill("new mapping");
  await expect(dialog.getByRole("option", { name: "New mapping" })).toHaveAttribute("aria-selected", "true");
  await input.press("Enter");
  await expect(page.getByRole("dialog", { name: "New mapping" })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await page.keyboard.press("Meta+k");
  await input.fill("mapping source");
  await dialog.getByRole("option", { name: "Add mapping source" }).click();
  await expect(page.getByRole("dialog").getByLabel("Git repository URL")).toBeVisible();
});

test("quick jump searches the active workspace and opens a specific item", async ({ page }) => {
  const entry = catalogEntry("Northstar", "movie/1");
  await mockApi(page, async (route) => {
    const url = new URL(route.request().url());
    if (url.pathname === "/api/v1/connections") return json(route, [{ ...connection, sources: [source] }]);
    if (url.pathname === `/api/v1/sources/${sourceId}/items/${utf8Hex(entry.item.key)}`) return json(route, entry.item);
    if (url.pathname === `/api/v1/sources/${sourceId}/items`) {
      expect(url.searchParams.get("descendants")).toBe("true");
      return json(route, catalogPage([entry]));
    }
    return fallback(route);
  });
  await page.goto("/catalog");
  await page.getByRole("button", { name: "Quick jump" }).click();
  await page.getByRole("dialog").getByRole("combobox").fill("north");
  await page.getByRole("option", { name: /Northstar/ }).click();
  await expect(page.getByRole("region", { name: "Catalog details for Northstar" })).toBeVisible();
});

test("onboarding lets you preview any step without changing actual progress", async ({ page }) => {
  await mockApi(page, (route) =>
    new URL(route.request().url()).pathname === "/api/v1/connections" ? json(route, []) : fallback(route),
  );
  await page.goto("/activity");
  const guide = page.getByRole("region", { name: "Get started" });
  const account = guide.getByRole("tab", { name: "Account" });
  await expect(account).toHaveAttribute("aria-selected", "true");
  await expect(guide.getByRole("link", { name: "New connection" })).toHaveAttribute(
    "href",
    "/integrations/connections?create=1",
  );
  await guide.getByRole("tab", { name: "Source" }).click();
  await expect(guide.getByRole("link", { name: "Add source" })).toBeVisible();
  await page.keyboard.press("ArrowRight");
  await expect(guide.getByRole("link", { name: "Browse providers" })).toHaveAttribute(
    "href",
    "/integrations/providers",
  );
  await guide.getByRole("tab", { name: "Libraries" }).click();
  await expect(guide.getByRole("link", { name: "Manage connections" })).toHaveAttribute(
    "href",
    "/integrations/connections",
  );
  await expect(guide.getByText("2 of 4 complete")).toBeVisible();
  await expect(account).toHaveAttribute("aria-current", "step");
});

test("a fresh workspace points to provider setup", async ({ page }) => {
  await mockApi(page, async (route) => {
    if (["/api/v1/connections", "/api/v1/providers"].includes(new URL(route.request().url()).pathname))
      return json(route, []);
    return fallback(route);
  });
  await page.goto("/activity");
  await page.getByRole("region", { name: "Get started" }).getByRole("link", { name: "Add source" }).click();
  await expect(page).toHaveURL(/\/integrations\/sources\?add=1$/);
});
