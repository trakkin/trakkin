import { instanceSettings, mockApi } from "#tests/support/api.ts";
import { expect, test } from "#tests/support/app.ts";
import { administrator } from "#tests/support/session.ts";

test("the only sign-in method can't be turned off, and session limits can be reset", async ({ page }) => {
  const settings = instanceSettings();
  const defaults = instanceSettings();
  await mockApi(page, {
    "GET /settings/instance": settings,
    "PUT /settings/instance": ({ body }) => {
      for (const { variable, value } of body.options) {
        const index = settings.options.findIndex((option) => option.variable === variable);
        settings.options[index] =
          value === null ? defaults.options[index] : { ...settings.options[index], value, source: "application" };
      }
      return settings;
    },
  });
  await page.goto("/admin/configuration");
  await expect(page.getByRole("switch", { name: "Password sign-in" })).toBeChecked();
  await expect(page.getByRole("switch", { name: "Password sign-in" })).toBeDisabled();
  const registration = page.getByRole("switch", { name: "Automatic registration" });
  const lifetime = page.getByRole("textbox", { name: "Session lifetime" });
  const idle = page.getByRole("textbox", { name: "Idle timeout" });
  const save = page.getByRole("button", { name: "Save changes" });
  await registration.click();
  await save.click();
  await expect(save).toHaveCount(0);
  await lifetime.fill("2y");
  await idle.fill("15m");
  await save.click();
  await expect(save).toHaveCount(0);
  await page.reload();
  await expect(registration).not.toBeChecked();
  await expect(lifetime).toHaveValue("2y");
  await expect(idle).toHaveValue("15m");
  await idle.clear();
  await page.getByRole("button", { name: "Reset Session lifetime to default" }).click();
  await save.click();
  await expect(save).toHaveCount(0);
  await expect(idle).toHaveAttribute("placeholder", "never");
  await expect(lifetime).toHaveValue("");
  await expect(lifetime).toHaveAttribute("placeholder", "24h");
});

test("an administrator can change their password and verify OpenID Connect", async ({ page }) => {
  await mockApi(page, {
    "GET /users": [{ ...administrator, password: true, oidc: false, disabled: false, activeSessions: 2 }],
    "PUT /settings/sign-in/password": ({ body }) => {
      expect(body).toEqual({ currentPassword: "previous password", password: "replacement password" });
    },
    "POST /settings/sign-in/oidc": ({ body }) => {
      expect(body).toEqual({ issuer: "https://id.example", clientId: "admin", clientSecret: "example" });
      return { url: "/admin/configuration?verified=1" };
    },
  });
  await page.goto("/admin/users");
  await page.getByRole("button", { name: "Alex", exact: true }).last().click();
  const dialog = page.getByRole("dialog");
  const change = dialog.getByRole("button", { name: "Change password" });
  const confirm = dialog.getByLabel("Confirm password", { exact: true });
  await change.click();
  await dialog.getByLabel("Current password", { exact: true }).fill("previous password");
  await dialog.getByLabel("New password", { exact: true }).fill("replacement password");
  await confirm.fill("mismatch");
  await change.click();
  await expect(dialog.getByRole("alert")).toContainText("don't match");
  await confirm.fill("replacement password");
  await change.click();
  await expect(page.getByText("Password changed.", { exact: false })).toBeVisible();
  await page.getByRole("link", { name: "Configuration", exact: true }).click();
  await page.getByRole("textbox", { name: "Issuer URL" }).fill("https://id.example");
  await page.getByRole("textbox", { name: "Client ID" }).fill("admin");
  await page.getByLabel("Client secret", { exact: true }).fill("example");
  await page.getByRole("button", { name: "Verify and save" }).click();
  await expect(page).toHaveURL(/verified=1$/);
});

test("OpenID Connect can only be disconnected once a password works", async ({ page }) => {
  let password = false;
  let connected = true;
  await mockApi(page, {
    "GET /users": () => [{ ...administrator, password, oidc: connected, activeSessions: 1, disabled: false }],
    "GET /settings/sign-in": () => ({
      hasPassword: password,
      managed: false,
      ownerLinked: connected,
      hasSecret: connected,
      issuer: connected ? "https://identity.example" : null,
      clientId: connected ? "trakkin" : null,
    }),
    "POST /settings/sign-in/password": ({ body }) => {
      expect(body).toEqual({ username: "alex", password: "my backup password" });
      password = true;
    },
    "DELETE /settings/sign-in/oidc": () => {
      expect(password).toBe(true);
      connected = false;
    },
  });
  await page.goto("/admin/configuration");
  const issuer = page.getByRole("textbox", { name: "Issuer URL" });
  const disconnect = page.getByRole("button", { name: "Disconnect" });
  await expect(issuer).toHaveValue("https://identity.example");
  await expect(disconnect).toHaveCount(0);
  await page.getByRole("link", { name: "Add a password in Users" }).click();
  await page.getByRole("button", { name: "Add password" }).click();
  const dialog = page.getByRole("dialog");
  await dialog.getByRole("textbox", { name: "Username", exact: true }).fill("alex");
  await dialog.getByLabel("New password", { exact: true }).fill("my backup password");
  await dialog.getByLabel("Confirm password", { exact: true }).fill("my backup password");
  await dialog.getByRole("button", { name: "Add password" }).click();
  await expect(page.getByText("Password added.")).toBeVisible();
  await page.getByRole("link", { name: "Configuration", exact: true }).click();
  await disconnect.click();
  await page.getByRole("alertdialog").getByRole("button", { name: "Disconnect" }).click();
  await expect(issuer).toHaveValue("");
  await expect(issuer).toBeEditable();
});
