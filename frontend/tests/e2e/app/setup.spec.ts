import { administrator, apiError, connection, fallback, json, mockApi, runId, source } from "#tests/support/api.ts";
import { expect, expectNoHorizontalOverflow, test } from "#tests/support/app.ts";

const code = "console-only-code";

test("first run presents one decision at a time and leads into optional onboarding", async ({ page }) => {
  let configured = false;
  await mockApi(page, async (route) => {
    const request = route.request();
    const path = new URL(request.url()).pathname;
    if (path === "/api/v1/auth/session")
      return json(route, {
        user: configured ? administrator : null,
        setupRequired: !configured,
        authenticationDisabled: false,
        canDisableAuthentication: false,
        password: configured,
        oidc: false,
      });
    if (path === "/api/v1/auth/setup/verify") {
      if (request.postDataJSON().code !== code) return apiError(route, 403, "access_denied", "Check the console code.");
      return route.fulfill({ status: 204 });
    }
    if (path === "/api/v1/auth/setup/password") {
      expect(request.postDataJSON()).toEqual({ code, credentials: { username: "Alex", password: "my test password" } });
      configured = true;
      return route.fulfill({ status: 204 });
    }
    expect(configured).toBe(true);
    return fallback(route);
  });
  await page.goto("/activity");
  await expect(page.getByRole("heading", { name: "Welcome to Trakkin" })).toBeVisible();
  await expect(page.getByLabel("Username")).toHaveCount(0);
  const setupCode = page.getByLabel("Setup code");
  const next = page.getByRole("button", { name: "Continue", exact: true });
  await setupCode.fill("old-code");
  await next.click();
  await expect(page.getByRole("alert")).toContainText("Check the console code.");
  await setupCode.fill(code);
  await next.click();
  await expect(page.getByLabel("Username")).toBeFocused();
  await expect(page.getByRole("button", { name: "Continue without sign-in" })).toHaveCount(0);
  await expect(page.getByLabel("Issuer URL")).toHaveCount(0);
  await page.getByRole("button", { name: "Use OpenID Connect instead" }).click();
  await expect(page.getByLabel("Issuer URL")).toBeVisible();
  await expect(page.getByText(`${new URL(page.url()).origin}/api/v1/auth/oidc/callback`)).toBeVisible();
  await expect(page.getByRole("button", { name: "Copy callback URL" })).toBeVisible();
  await expectNoHorizontalOverflow(page);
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
  await expect(guide).toBeVisible();
  await expect(page.getByText("No highlights yet")).toHaveCount(0);
  await guide.getByText("About shared sources").click();
  await expect(guide.getByRole("link", { name: "Mapping sources" })).toHaveAttribute("href", "/mappings/sources");
  await guide.getByRole("button", { name: "Not now" }).click();
  await page.reload();
  await page.getByRole("button", { name: "Resume setup" }).click();
  await expect(guide.getByRole("link", { name: "New connection" })).toBeVisible();
  expect(await page.evaluate(() => JSON.stringify([localStorage, sessionStorage]))).not.toContain(code);
});

test("shared access needs confirmation and has no account or sign-out controls", async ({ page }) => {
  let shared = false;
  await mockApi(page, async (route) => {
    const request = route.request();
    const path = new URL(request.url()).pathname;
    if (path === "/api/v1/auth/session")
      return json(route, {
        user: shared ? { ...administrator, name: "Shared workspace" } : null,
        setupRequired: !shared,
        authenticationDisabled: shared,
        canDisableAuthentication: !shared,
        password: false,
        oidc: false,
      });
    if (path === "/api/v1/auth/setup/verify") return route.fulfill({ status: 204 });
    if (path === "/api/v1/auth/setup/without-authentication") {
      expect(request.method()).toBe("POST");
      expect(request.postDataJSON()).toEqual({ code });
      shared = true;
      return route.fulfill({ status: 204 });
    }
    expect(shared).toBe(true);
    return fallback(route);
  });
  await page.goto("/activity");
  await page.getByLabel("Setup code").fill(code);
  await page.getByRole("button", { name: "Continue", exact: true }).click();
  const skip = page.getByRole("button", { name: "Continue without sign-in" });
  await skip.click();
  const dialog = page.getByRole("alertdialog");
  await expect(dialog).toContainText("administrator access");
  await expect(dialog).toContainText("TRAKKIN_APP_AUTH_ENABLED=true");
  await dialog.getByRole("button", { name: "Cancel" }).click();
  await expect(dialog).toHaveCount(0);
  expect(shared).toBe(false);
  await skip.click();
  await dialog.getByRole("button", { name: "Disable sign-in" }).click();
  const guide = page.getByRole("region", { name: "Get started" });
  await expect(guide.getByRole("tab", { name: "Provider" })).toBeVisible();
  await page.reload();
  await expect(guide).toBeVisible();
  await expect(page.getByRole("button", { name: "Account", exact: true })).toHaveCount(0);
  await page.goto("/admin/configuration");
  await expect(page.getByText(/administrator access/)).toBeVisible();
});

test("the guide leads from connected libraries to a first sync", async ({ page }) => {
  const connected = { ...connection, sources: [source] };
  const connections = [connected];
  await mockApi(page, (route) =>
    new URL(route.request().url()).pathname === "/api/v1/connections" ? json(route, connections) : fallback(route),
  );
  await page.goto("/activity");
  const guide = page.getByRole("region", { name: "Get started" });
  await expect(guide.getByRole("heading", { name: "Connect a service to sync with" })).toBeVisible();
  connections.push({ ...connected, id: runId });
  await page.reload();
  await expect(guide.getByRole("heading", { name: "Create your first sync" })).toBeVisible();
  await guide.getByRole("link", { name: "Create policy" }).click();
  await expect(page.getByRole("region", { name: "Read from" })).toBeVisible();
});

test("people without administrator access aren't asked to install providers", async ({ page }) => {
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/auth/session")
      return json(route, {
        user: { ...administrator, admin: false },
        setupRequired: false,
        authenticationDisabled: false,
        canDisableAuthentication: false,
        password: true,
        oidc: false,
      });
    if (path === "/api/v1/providers") return json(route, []);
    expect(path).not.toBe("/api/v1/provider-sources");
    return fallback(route);
  });
  await page.goto("/activity");
  const guide = page.getByRole("region", { name: "Get started" });
  await expect(guide).toContainText("Ask your administrator");
  await expect(guide.getByRole("link")).toHaveCount(0);
  await page.getByRole("button", { name: "Account", exact: true }).click();
  await expect(page.getByRole("menuitem", { name: "Sign-in methods" })).toHaveCount(0);
  for (const path of ["/admin", "/admin/configuration", "/admin/users", "/admin/logs", "/admin/audit"]) {
    await page.goto(path);
    await expect(page.getByText("Only administrators can open this page.")).toBeVisible();
  }
});
