import { apiError, connection, fallback, json, mockApi } from "#tests/support/api.ts";
import { expect, test } from "#tests/support/app.ts";

test("search reset keeps keyboard focus and refresh preserves filters", async ({ page }) => {
  const refresh = Promise.withResolvers<void>();
  let loaded = false;
  await mockApi(page, async (route) => {
    if (new URL(route.request().url()).pathname !== "/api/v1/connections") return fallback(route);
    if (loaded) await refresh.promise;
    loaded = true;
    return json(route, []);
  });
  await page.goto("/integrations/connections");
  const search = page.getByRole("textbox", { name: "Search connections" });
  await search.fill("archive");
  const trigger = page.getByRole("button", { name: "Refresh integrations" });
  await trigger.click();
  await expect(trigger).toBeDisabled();
  await expect(trigger).toHaveAttribute("aria-busy", "true");
  refresh.resolve();
  await expect(trigger).toBeEnabled();
  await expect(search).toHaveValue("archive");
  await page.getByRole("button", { name: "Clear search", exact: true }).click();
  await expect(search).toHaveValue("");
  await expect(search).toBeFocused();
  await search.fill("library");
  await search.press("Escape");
  await expect(search).toHaveValue("");
  await expect(search).toBeFocused();
});

test("connection renaming keeps focus and recovers from errors", async ({ page }) => {
  await mockApi(page, async (route) => {
    const request = route.request();
    const path = new URL(request.url()).pathname;
    if (path === "/api/v1/connections") return json(route, [{ ...connection, sources: [] }]);
    if (path === `/api/v1/connections/${connection.id}` && request.method() === "PATCH")
      return apiError(route, 409, "invalid_name", "That name is already taken.");
    return fallback(route);
  });
  await page.goto("/integrations/connections");
  const trigger = page.getByRole("button", { name: `Actions for ${connection.displayName}` });
  await trigger.press("Enter");
  await page.getByRole("menuitem", { name: "Rename" }).press("Enter");
  const editor = page.getByRole("dialog", { name: "Rename connection" });
  const name = editor.getByRole("textbox", { name: "Name" });
  await expect(name).toBeFocused();
  await name.fill("Duplicate");
  await name.press("Enter");
  await expect(editor.getByRole("alert")).toHaveText("That name is already taken.");
  await expect(name).toHaveValue("Duplicate");
  await expect(name).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(trigger).toBeFocused();
});

test("an unavailable connection shows its next attempt and recovers in place", async ({ page }) => {
  await page.clock.install();
  let online = false;
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/connections") {
      const status = online
        ? { status: "ready" }
        : {
            status: "unavailable",
            retryAt: Date.now() + 8000,
            discoveryError: "Server is offline.",
          };
      return json(route, [{ ...connection, ...status, sources: [] }]);
    }
    if (path.endsWith("/inspection"))
      return json(route, {
        fields: [],
        settings: [],
        configuredSecretKeys: [],
        fieldProblems: [],
        authenticationMethods: [],
      });
    return fallback(route);
  });
  await page.goto("/integrations/connections");
  const row = page.getByRole("listitem", { name: connection.displayName });
  await expect(row).toContainText("Retry scheduled");
  await row.getByRole("button", { name: /Expand/ }).click();
  await expect(row).toContainText("Server is offline.");
  await expect(row.getByRole("button", { name: "Retry now" })).toBeVisible();
  online = true;
  await page.clock.fastForward(31_000);
  await expect(row).toContainText("Connected");
  await expect(row.getByRole("button", { name: "Retry now" })).toHaveCount(0);
  await expect(row.getByRole("tab", { name: "Settings & account" })).toBeVisible();
});
