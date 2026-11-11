import { configuration, fallback, json, mockApi } from "$tests/support/api";
import { expect, expectNoHorizontalOverflow, test } from "$tests/support/app";

test("the environment override of sign-in is read-only in a shared workspace", async ({ page }) => {
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/auth/session")
      return json(route, {
        user: { id: "00000000-0000-0000-0000-000000000001", name: "Shared workspace", admin: true },
        setupRequired: false,
        authenticationDisabled: true,
        canDisableAuthentication: false,
        password: false,
        oidc: false,
      });
    if (path === "/api/v1/settings/instance")
      return json(route, {
        ...configuration,
        authManaged: true,
      });
    return fallback(route);
  });
  await page.goto("/admin/configuration");
  await expect(page.getByRole("region", { name: "Authentication" })).toContainText("Set by environment");
  await expect(page.getByRole("link", { name: "Users", exact: true })).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Save changes" })).toHaveCount(0);
  await expectNoHorizontalOverflow(page);
  await page.goto("/admin/users");
  await expect(page.getByText("Turn on sign-in to manage users.")).toBeVisible();
});

test("configuration shows defaults and keeps managed values read-only", async ({ page }) => {
  await mockApi(page, async (route) => {
    if (new URL(route.request().url()).pathname === "/api/v1/settings/sign-in")
      return json(route, {
        managed: true,
        hasPassword: true,
        ownerLinked: true,
        issuer: "https://identity.example",
        clientId: "trakkin",
        hasSecret: true,
      });
    return fallback(route);
  });
  await page.goto("/admin/configuration");
  const help = page.getByRole("button", { name: "About Session lifetime" });
  await help.click();
  await expect(page.getByRole("dialog", { name: "About Session lifetime" })).toContainText("24h");
  await page.keyboard.press("Escape");
  await expect(page.getByRole("textbox", { name: "Session lifetime" })).toHaveValue("");
  await expect(page.getByRole("textbox", { name: "Issuer URL" })).toBeDisabled();
  await expect(page.getByRole("textbox", { name: "Client ID" })).toHaveValue("trakkin");
  await expect(page.getByLabel("Client secret", { exact: true })).toBeDisabled();
  await expect(page.getByRole("switch", { name: "Password sign-in" })).toBeEnabled();
  await page.getByRole("button", { name: "About Require sign-in" }).click();
  await expect(page.getByRole("dialog", { name: "About Require sign-in" })).toContainText("Restart Trakkin");
  await expect(page.getByRole("dialog", { name: "About Require sign-in" })).not.toContainText("TRAKKIN_APP_");
  await page.keyboard.press("Escape");
  await expectNoHorizontalOverflow(page);
});

test("sign-in policy protects administrator access and saves registration and session settings", async ({ page }) => {
  const settings = structuredClone(configuration);
  await mockApi(page, async (route) => {
    const request = route.request();
    if (new URL(request.url()).pathname !== "/api/v1/settings/instance") return fallback(route);
    if (request.method() === "PUT") {
      for (const { variable, value } of request.postDataJSON().options) {
        const option = settings.options.find((entry) => entry.variable === variable)!;
        option.value = value ?? configuration.options.find((entry) => entry.variable === variable)!.value;
        option.source = value === null ? "default" : "application";
      }
    }
    return json(route, settings);
  });
  await page.goto("/admin/configuration");
  const passwords = page.getByRole("switch", { name: "Password sign-in" });
  await expect(passwords).toBeChecked();
  await expect(passwords).toBeDisabled();
  await expect(page.getByText("Your only sign-in method")).toBeVisible();
  await page.getByRole("button", { name: "About Password sign-in" }).click();
  await expect(page.getByRole("dialog", { name: "About Password sign-in" })).toContainText("To turn off passwords");
  await page.keyboard.press("Escape");
  const automatic = page.getByRole("switch", { name: "Automatic registration" });
  await automatic.click();
  const save = page.getByRole("button", { name: "Save changes" });
  await save.click();
  await expect(save).toHaveCount(0);
  const lifetime = page.getByRole("textbox", { name: "Session lifetime" });
  await lifetime.fill("2y");
  const idle = page.getByRole("textbox", { name: "Idle timeout" });
  await page.getByRole("button", { name: "About Idle timeout" }).click();
  await expect(page.getByRole("dialog", { name: "About Idle timeout" })).toContainText("Leave blank or enter never");
  await page.keyboard.press("Escape");
  await idle.fill("15m");
  await save.click();
  await expect(save).toHaveCount(0);
  await page.reload();
  await expect(automatic).not.toBeChecked();
  await expect(lifetime).toHaveValue("2y");
  await expect(idle).toHaveValue("15m");
  await idle.clear();
  await page.getByRole("button", { name: "Reset Session lifetime to default" }).click();
  await save.click();
  await expect(save).toHaveCount(0);
  await expect(idle).toHaveValue("");
  await expect(idle).toHaveAttribute("placeholder", "never");
  await expect(lifetime).toHaveValue("");
  await expect(lifetime).toHaveAttribute("placeholder", "24h");
  await expectNoHorizontalOverflow(page);
});
