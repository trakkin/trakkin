import { apiError, mockApi } from "#tests/support/api.ts";
import { expect, test } from "#tests/support/app.ts";
import { connection } from "#tests/support/connections.ts";
import { administrator, session } from "#tests/support/session.ts";

const code = "console-only-code";

test("the first run creates the account and leads to the guide", { tag: "@mobile" }, async ({ page }) => {
  let configured = false;
  await mockApi(page, {
    "GET /auth/session": () =>
      session({ user: configured ? administrator : null, setupRequired: !configured, password: configured }),
    "POST /auth/setup/verify": ({ body }) =>
      body.code === code ? undefined : apiError(403, "access_denied", "Check the console code."),
    "POST /auth/setup/password": ({ body }) => {
      expect(body).toEqual({ code, credentials: { username: "Alex", password: "my test password" } });
      configured = true;
    },
  });
  await page.goto("/activity");
  const setupCode = page.getByLabel("Setup code");
  const next = page.getByRole("button", { name: "Continue", exact: true });
  await expect(page.getByLabel("Username")).toHaveCount(0);
  await setupCode.fill("old-code");
  await next.click();
  await expect(page.getByRole("alert")).toContainText("Check the console code.");
  await setupCode.fill(code);
  await next.click();
  await expect(page.getByLabel("Username")).toBeFocused();
  await expect(page.getByRole("button", { name: "Continue without sign-in" })).toHaveCount(0);
  const oidc = page.getByRole("button", { name: "Use OpenID Connect instead" });
  await oidc.click();
  await expect(page.getByText(`${new URL(page.url()).origin}/api/v1/auth/oidc/callback`)).toBeVisible();
  await page.getByRole("button", { name: "Back", exact: true }).click();
  await page.getByLabel("Username").fill("Alex");
  await page.getByLabel("Password", { exact: true }).fill("my test password");
  await page.getByLabel("Confirm password").fill("different password");
  const submit = page.getByRole("button", { name: "Create account" });
  await submit.click();
  await expect(page.getByRole("alert")).toContainText("passwords don't match");
  await page.getByLabel("Confirm password").fill("my test password");
  await submit.click();
  const guide = page.getByRole("region", { name: "Get started" });
  await guide.getByRole("button", { name: "Not now" }).click();
  await page.reload();
  await page.getByRole("button", { name: "Resume setup" }).click();
  await expect(guide.getByRole("link", { name: "New connection" })).toBeVisible();
  expect(await page.evaluate(() => JSON.stringify([localStorage, sessionStorage]))).not.toContain(code);
});

test("a workspace without sign-in needs confirmation and has no account controls", async ({ page }) => {
  await page.addInitScript(() => Object.defineProperty(window, "isSecureContext", { value: false }));
  let shared = false;
  await mockApi(page, {
    "GET /auth/session": () =>
      session({
        user: shared ? { ...administrator, name: "Shared workspace" } : null,
        setupRequired: !shared,
        authenticationDisabled: shared,
        canDisableAuthentication: !shared,
        password: false,
      }),
    "POST /auth/setup/verify": undefined,
    "POST /auth/setup/without-authentication": ({ body }) => {
      expect(body).toEqual({ code });
      shared = true;
    },
  });
  await page.goto("/activity");
  await expect(page.getByRole("alert")).toContainText("without encryption");
  await page.getByRole("button", { name: "Dismiss HTTP warning" }).click();
  await page.getByLabel("Setup code").fill(code);
  await page.getByRole("button", { name: "Continue", exact: true }).click();
  await expect(page.getByLabel("Username")).toBeFocused();
  await expect(page.getByRole("button", { name: "Use OpenID Connect instead" })).toHaveCount(0);
  const skip = page.getByRole("button", { name: "Continue without sign-in" });
  const dialog = page.getByRole("alertdialog");
  await skip.click();
  await expect(dialog).toContainText("administrator access");
  await dialog.getByRole("button", { name: "Cancel" }).click();
  await expect(dialog).toHaveCount(0);
  expect(shared).toBe(false);
  await skip.click();
  await dialog.getByRole("button", { name: "Disable sign-in" }).click();
  await expect(page.getByRole("region", { name: "Get started" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Account", exact: true })).toHaveCount(0);
});

test("the guide leads from connected libraries to a first sync", async ({ page }) => {
  const connections = [connection()];
  await mockApi(page, { "GET /connections": () => connections });
  await page.goto("/activity");
  const guide = page.getByRole("region", { name: "Get started" });
  await expect(guide.getByRole("heading", { name: "Connect a service to sync with" })).toBeVisible();
  connections.push(connection({ id: "second" }));
  await page.reload();
  await guide.getByRole("link", { name: "New policy" }).click();
  await expect(page.getByRole("region", { name: "Read from" })).toBeVisible();
});

test("a member is sent to the administrator and can't open administration pages", async ({ page }) => {
  await mockApi(page, {
    "GET /auth/session": session({ user: { ...administrator, admin: false } }),
    "GET /providers": [],
  });
  await page.goto("/activity");
  const guide = page.getByRole("region", { name: "Get started" });
  await expect(guide).toContainText("Ask your administrator");
  await expect(guide.getByRole("link")).toHaveCount(0);
  for (const path of ["/admin/logs", "/mappings/sources"]) {
    await page.goto(path);
    await expect(page.getByText("Only administrators can open this page.")).toBeVisible();
  }
});
