import { instanceSettings, mockApi } from "#tests/support/api.ts";
import { expect, test } from "#tests/support/app.ts";
import { administrator, session } from "#tests/support/session.ts";

test("a changed address is saved on its own and can be undone before the restart", async ({ page }) => {
  const publicUrl = "https://media.example.org/team/reader";
  const bindAddress = "[::1]:9090";
  const saves: unknown[] = [];
  let settings = instanceSettings({ bindAddress: null, bindAddressManaged: false });
  await mockApi(page, {
    "GET /settings/instance": () => settings,
    "PUT /settings/instance": ({ body }) => {
      saves.push(body);
      settings = { ...settings, ...body };
      return settings;
    },
  });
  await page.goto("/admin/configuration");
  const url = page.getByRole("textbox", { name: "Public URL" });
  const save = page.getByRole("button", { name: "Save changes" });
  const restart = page.getByRole("alert").filter({ hasText: "Restart Trakkin" });
  await expect(save).toHaveCount(0);
  await url.fill("http://media.example.org");
  await expect(page.getByText(/without encryption/)).toBeVisible();
  await url.fill(publicUrl);
  await save.click();
  await expect(restart).toContainText(publicUrl);
  await page.reload();
  await expect(url).toHaveValue(publicUrl);
  await url.clear();
  await save.click();
  await expect(restart).toHaveCount(0);
  await page.getByRole("textbox", { name: "Bind address and port" }).fill(bindAddress);
  await save.click();
  await expect(restart).toContainText(bindAddress);
  expect(saves).toEqual([{ publicUrl }, { publicUrl: null }, { bindAddress }]);
});

test("settings from the environment are shown but can't be changed", async ({ page }) => {
  const settings = instanceSettings({
    activePublicUrl: "https://example.org/reader",
    publicUrl: "https://example.org/reader",
    publicUrlManaged: true,
  });
  const interval = settings.options.find(({ variable }) => variable === "TRAKKIN_APP_UPDATE_CHECK_INTERVAL")!;
  Object.assign(interval, { source: "environment", value: "7d" });
  await mockApi(page, {
    "GET /settings/instance": settings,
    "GET /settings/sign-in": {
      managed: true,
      hasPassword: true,
      ownerLinked: true,
      issuer: "https://identity.example",
      clientId: "trakkin",
      hasSecret: true,
    },
  });
  await page.goto("/admin/configuration");
  for (const [name, value] of [
    ["Public URL", "https://example.org/reader"],
    ["Bind address and port", "127.0.0.1:8725"],
    ["Check interval", "7d"],
    ["Issuer URL", "https://identity.example"],
    ["Client ID", "trakkin"],
  ]) {
    await expect(page.getByRole("textbox", { name })).toHaveValue(value);
    await expect(page.getByRole("textbox", { name })).toBeDisabled();
  }
  await expect(page.getByLabel("Client secret", { exact: true })).toBeDisabled();
  await expect(page.getByRole("textbox", { name: "Session lifetime" })).toBeEnabled();
});

test("a shared workspace has no users to manage", async ({ page }) => {
  await mockApi(page, {
    "GET /auth/session": session({
      user: { ...administrator, name: "Shared workspace" },
      authenticationDisabled: true,
      password: false,
    }),
  });
  await page.goto("/admin/configuration");
  await expect(page.getByText(/administrator access/)).toBeVisible();
  await expect(page.getByRole("link", { name: "Users", exact: true })).toHaveCount(0);
  await page.getByRole("button", { name: "Quick jump" }).click();
  await page.getByRole("combobox", { name: "Quick jump" }).fill("users");
  await expect(page.getByRole("option", { name: "Users" })).toHaveCount(0);
  await page.goto("/admin/users");
  await expect(page.getByText("Turn on sign-in to manage users.")).toBeVisible();
});
