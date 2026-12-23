import { overview } from "#tests/e2e/admin/fixtures.ts";
import { configuration, fallback, json, mockApi } from "#tests/support/api.ts";
import { expect, expectNoHorizontalOverflow, test } from "#tests/support/app.ts";

test("an administrator can save a public URL and undo a pending change", async ({ page }) => {
  const address = "https://media.example.org/team/reader";
  let publicUrl: string | null = null;
  await mockApi(page, async (route) => {
    const request = route.request();
    if (new URL(request.url()).pathname === "/api/v1/admin/overview") return json(route, overview);
    if (new URL(request.url()).pathname !== "/api/v1/settings/instance") return fallback(route);
    if (request.method() === "PUT") {
      const input = request.postDataJSON();
      expect(input).toEqual({ publicUrl: publicUrl ? null : address });
      publicUrl = input.publicUrl;
    }
    return json(route, {
      publicUrl,
      activePublicUrl: null,
      ...configuration,
      publicUrlManaged: false,
      publicUrlRequired: false,
    });
  });
  await page.goto("/activity");
  if ((page.viewportSize()?.width ?? 0) < 1024) {
    await page.getByRole("button", { name: "Open navigation" }).click();
    await page.getByRole("menuitem", { name: "Administration" }).click();
  } else {
    await page.getByRole("link", { name: "Administration" }).click();
  }
  await expect(page.getByText("Server healthy")).toBeVisible();
  await page.getByRole("link", { name: "Configuration", exact: true }).click();
  const input = page.getByRole("textbox", { name: "Public URL" });
  const save = page.getByRole("button", { name: "Save changes" });
  await expect(save).toHaveCount(0);
  await input.fill("http://media.example.org");
  await expect(page.getByText(/without encryption/)).toBeVisible();
  await input.fill(address);
  await save.click();
  await expect(page.getByRole("alert")).toContainText("Restart Trakkin");
  await page.reload();
  await expect(input).toHaveValue(address);
  await expect(page.getByRole("alert")).toContainText(address);
  await expect(page.getByText("Currently serving at")).toContainText(new URL(page.url()).origin);
  await expectNoHorizontalOverflow(page);
  await input.clear();
  await save.click();
  await expect(page.getByRole("alert")).toHaveCount(0);
  await expect(page.getByText("No restart needed.", { exact: false })).toBeVisible();
});

test("the environment override is read-only in a shared workspace", async ({ page }) => {
  const url = "https://example.org/reader";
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
        activePublicUrl: url,
        publicUrl: url,
        ...configuration,
        authManaged: true,
        publicUrlManaged: true,
        publicUrlRequired: false,
      });
    return fallback(route);
  });
  await page.goto("/admin/configuration");
  await expect(page.getByRole("textbox", { name: "Public URL" })).toHaveValue(url);
  await expect(page.getByRole("textbox", { name: "Public URL" })).toBeDisabled();
  await expect(page.getByText("TRAKKIN_APP_PUBLIC_URL")).toBeVisible();
  await expect(page.getByText("TRAKKIN_APP_BIND")).toBeVisible();
  await expect(page.getByRole("region", { name: "Authentication" })).toContainText("Set by environment");
  await expect(page.getByRole("link", { name: "Users", exact: true })).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Save changes" })).toHaveCount(0);
  await expectNoHorizontalOverflow(page);
  await page.getByRole("button", { name: "Quick jump" }).click();
  await page.getByRole("combobox").fill("users");
  await expect(page.getByRole("option", { name: "Users" })).toHaveCount(0);
  await page.goto("/admin/users");
  await expect(page.getByText("Turn on sign-in to manage users.")).toBeVisible();
});

test("bind changes are saved independently of a managed public URL", async ({ page }) => {
  let bindAddress: string | null = null;
  await mockApi(page, async (route) => {
    const request = route.request();
    if (new URL(request.url()).pathname !== "/api/v1/settings/instance") return fallback(route);
    if (request.method() === "PUT") {
      expect(request.postDataJSON()).toEqual({ bindAddress: "[::1]:9090" });
      bindAddress = request.postDataJSON().bindAddress;
    }
    const url = "https://example.org/media";
    return json(route, {
      ...configuration,
      activePublicUrl: url,
      publicUrl: url,
      publicUrlManaged: true,
      publicUrlRequired: false,
      bindAddressManaged: false,
      bindAddress,
    });
  });
  await page.goto("/admin/configuration");
  await page.getByRole("textbox", { name: "Bind address and port" }).fill("[::1]:9090");
  await page.getByRole("button", { name: "Save changes" }).click();
  await expect(page.getByRole("alert")).toContainText("[::1]:9090");
  await expect(page.getByText("Listening on")).toContainText("127.0.0.1:8725");
  await expectNoHorizontalOverflow(page);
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
  const publicUrl = page.getByRole("textbox", { name: "Public URL" });
  await expect(publicUrl).toHaveAttribute("placeholder", new URL(page.url()).origin);
  const bind = page.getByRole("textbox", { name: "Bind address and port" });
  await expect(bind).toHaveValue("127.0.0.1:8725");
  await expect(bind).toBeDisabled();
  const help = page.getByRole("button", { name: "About Session lifetime" });
  await help.click();
  await expect(page.getByRole("dialog", { name: "About Session lifetime" })).toContainText("24h");
  await page.keyboard.press("Escape");
  await expect(page.getByRole("textbox", { name: "Session lifetime" })).toHaveValue("");
  await expect(page.getByRole("textbox", { name: "Check interval" })).toHaveAttribute("placeholder", "24h");
  await expect(page.getByRole("textbox", { name: "Issuer URL" })).toBeDisabled();
  await expect(page.getByRole("textbox", { name: "Client ID" })).toHaveValue("trakkin");
  await expect(page.getByLabel("Client secret", { exact: true })).toBeDisabled();
  await expect(page.getByRole("region", { name: "Database" })).toContainText("Change via environment");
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

test("backup history reflects manual backups and environment settings stay locked", async ({ page }) => {
  const settings = structuredClone(configuration);
  const destination = settings.options.find((entry) => entry.variable === "TRAKKIN_APP_BACKUP_DESTINATION")!;
  destination.source = "environment";
  destination.value = "/archives";
  let started = false;
  await mockApi(page, async (route) => {
    const request = route.request();
    const path = new URL(request.url()).pathname;
    if (path === "/api/v1/settings/instance") return json(route, settings);
    if (path !== "/api/v1/admin/backups") return fallback(route);
    if (request.method() === "POST") {
      started = true;
      return route.fulfill({ status: 202 });
    }
    return json(
      route,
      started
        ? [
            {
              id: "example",
              actor: "Alex",
              destination: "/archives",
              startedAt: 100,
              finishedAt: 1200,
              sizeBytes: 4096,
              removed: false,
              encrypted: true,
            },
          ]
        : [],
    );
  });
  await page.goto("/admin/configuration#backups");
  await expect(page.getByRole("textbox", { name: "Destination" })).toBeDisabled();
  await expect(page.getByText("Unencrypted", { exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Back up now" }).click();
  const row = page.getByRole("row").filter({ hasText: "Verified" });
  await expect(row.getByRole("cell", { name: "/archives/trakkin-example.tar.age", exact: true })).toBeVisible();
  await expectNoHorizontalOverflow(page);
});
