import { deletionImpact } from "#tests/e2e/connections/fixtures.ts";
import { apiError, mockApi } from "#tests/support/api.ts";
import { expect, test } from "#tests/support/app.ts";
import { connection, connectionId, library, libraryId, openConnection } from "#tests/support/connections.ts";

test("a new connection opens its settings and can be forgotten again", async ({ page }) => {
  let reads = 0;
  await mockApi(page, {
    "GET /connections": () => (++reads === 1 ? apiError(503, "unavailable", "Connections are unavailable") : []),
    "POST /connections": ({ body }) => connection({ ...body, status: "pending", libraries: [] }),
    "GET /connections/*/deletion-impact": deletionImpact,
    "DELETE /connections/*": ({ params, body }) => {
      expect(params).toEqual([connectionId]);
      expect(body).toEqual({ forget: true });
      return deletionImpact;
    },
  });
  await page.goto("/integrations/connections");
  await page.getByRole("alert").getByRole("button", { name: "Retry" }).click();
  await page.getByRole("button", { name: "New connection", exact: true }).first().click();
  await expect(page.getByLabel("Provider")).toHaveText("Fixture provider 1.0.0");
  await page.getByLabel("Connection name").fill("Fixture account");
  await page.getByRole("button", { name: "Continue" }).click();
  await expect(page.getByRole("button", { name: "Collapse Fixture account" }).first()).toBeVisible();

  const actions = page.getByRole("button", { name: "Actions for Fixture account" });
  await actions.press("Enter");
  await page.getByRole("menuitem", { name: "Disconnect" }).press("Enter");
  const dialog = page.getByRole("alertdialog", { name: "Disconnect Fixture account?" });
  await expect(dialog).toContainText("Saved credentials will be deleted.");
  await dialog.getByRole("checkbox", { name: /Forget this connection/ }).check();
  await dialog.getByRole("button", { name: "Forget connection" }).click();
  await expect(actions).toHaveCount(0);
  await expect(page.getByRole("button", { name: "New connection" }).first()).toBeFocused();
});

test("a failed rename keeps the typed name and can be retried", async ({ page }) => {
  const renamed = Promise.withResolvers<void>();
  let attempts = 0;
  await mockApi(page, {
    "GET /connections": [connection()],
    "PATCH /connections/*": async ({ body }) => {
      expect(body).toEqual({ displayName: "Renamed account" });
      if (++attempts === 1) return apiError(409, "invalid_name", "That name is already taken.");
      await renamed.promise;
      return connection(body);
    },
  });
  await page.goto("/integrations/connections");
  await page.getByRole("button", { name: "Actions for Fixture account" }).press("Enter");
  await page.getByRole("menuitem", { name: "Rename" }).press("Enter");
  const editor = page.getByRole("dialog", { name: "Rename connection" });
  const name = editor.getByRole("textbox", { name: "Name" });
  await expect(name).toBeFocused();
  await name.fill("  Renamed account  ");
  await name.press("Enter");
  await expect(editor.getByRole("alert")).toHaveText("That name is already taken.");
  await expect(name).toBeFocused();
  await name.press("Enter");
  await expect(name).toBeDisabled();
  await page.keyboard.press("Escape");
  await expect(editor).toBeVisible();
  renamed.resolve();
  await expect(editor).toBeHidden();
  await expect(page.getByRole("button", { name: "Actions for Renamed account" })).toBeFocused();
});

test("a rename survives a refresh that started before it", async ({ page }) => {
  const refreshing = Promise.withResolvers<void>();
  const refreshed = Promise.withResolvers<void>();
  let reads = 0;
  await mockApi(page, {
    "GET /connections": async () => {
      if (++reads === 2) {
        refreshing.resolve();
        await refreshed.promise;
      }
      return [connection()];
    },
    "PATCH /connections/*": ({ body }) => connection(body),
  });
  await page.goto("/integrations/connections");
  const refresh = page.getByRole("button", { name: "Refresh connections", exact: true });
  await refresh.click();
  await refreshing.promise;
  await page.getByRole("button", { name: "Actions for Fixture account" }).click();
  await page.getByRole("menuitem", { name: "Rename" }).click();
  await page.getByRole("dialog").getByLabel("Name").fill("Renamed account");
  await page.getByRole("button", { name: "Save changes" }).click();
  await expect(page.getByText("Renamed account", { exact: true })).toBeVisible();
  refreshed.resolve();
  await expect(refresh).toBeEnabled();
  await expect(page.getByText("Renamed account", { exact: true })).toBeVisible();
});

test("filters and a new connection's draft survive a refresh", async ({ page }) => {
  const refreshed = Promise.withResolvers<void>();
  let reads = 0;
  await mockApi(page, {
    "GET /connections": async () => {
      if (++reads > 1) await refreshed.promise;
      return [
        connection({ displayName: "Ready connection" }),
        connection({ id: "unavailable", displayName: "Unavailable connection", status: "unavailable" }),
        connection({ id: "disabled", displayName: "Disabled connection", status: "disabled" }),
      ];
    },
  });
  await page.goto("/integrations/connections");
  const status = page.getByRole("combobox", { name: "Connection status", exact: true });
  const search = page.getByRole("textbox", { name: "Search connections" });
  const name = page.getByRole("textbox", { name: "Connection name", exact: true });
  await status.click();
  await page.getByRole("option", { name: "Unavailable", exact: true }).click();
  await search.fill("unavailable");
  await expect(page.getByRole("button", { name: "Unavailable connection", exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "Ready connection", exact: true })).toHaveCount(0);
  await page.getByRole("button", { name: "New connection", exact: true }).click();
  await name.fill("Unsaved draft");
  const refresh = page.getByRole("button", { name: "Refresh connections", exact: true });
  await refresh.click();
  await expect(refresh).toBeDisabled();
  refreshed.resolve();
  await expect(refresh).toBeEnabled();
  await expect(status).toHaveText("Unavailable");
  await expect(search).toHaveValue("unavailable");
  await expect(name).toHaveValue("Unsaved draft");
  await status.click();
  await page.getByRole("option", { name: "Disabled", exact: true }).click();
  await expect(page.getByText("No matching connections", { exact: true })).toBeVisible();
  await search.clear();
  await expect(page.getByRole("button", { name: "Disabled connection", exact: true })).toBeVisible();
});

test("an unavailable connection shows its next attempt and recovers in place", async ({ page }) => {
  await page.clock.install();
  let online = false;
  await mockApi(page, {
    "GET /connections": () => [
      online
        ? connection({ libraries: [] })
        : connection({
            status: "unavailable",
            retryAt: Date.now() + 8_000,
            discoveryError: "Server is offline.",
            libraries: [],
          }),
    ],
  });
  await openConnection(page);
  const row = page.getByRole("listitem", { name: "Fixture account" });
  await expect(row).toContainText("Retry scheduled");
  await expect(row).toContainText("Server is offline.");
  await expect(row.getByRole("button", { name: "Retry" })).toBeVisible();
  online = true;
  await page.clock.fastForward(31_000);
  await expect(row).toContainText("Connected");
  await expect(row.getByRole("button", { name: "Retry" })).toHaveCount(0);
  await expect(row.getByRole("tab", { name: "Settings and account" })).toBeVisible();
});

test("a library name finds its connection and links to the catalog", async ({ page }) => {
  await mockApi(page, {
    "GET /connections": [
      connection({ libraries: [library({ displayName: "Weekend films" })] }),
      connection({ id: "other", displayName: "Other account" }),
    ],
  });
  await page.goto("/integrations/connections");
  await page.getByLabel("Search connections").fill("weekend");
  await expect(page.getByRole("listitem", { name: "Other account" })).toHaveCount(0);
  await page.getByRole("button", { name: "Expand Fixture account" }).first().click();
  await expect(page.getByRole("link", { name: "Open Weekend films in catalog" })).toHaveAttribute(
    "href",
    `/catalog?connection=${connectionId}&library=${libraryId}`,
  );
});
