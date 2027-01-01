import { expect, test } from "#tests/support/app.ts";
import { apiError, fallback, json, mockApi } from "#tests/support/legacy.ts";

test("a sign-out from another tab supersedes a pending session check", async ({ page, context }) => {
  const started = Promise.withResolvers<void>();
  const pending = Promise.withResolvers<void>();
  let sessions = 0;
  await context.route("**/api/v1/**", async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/auth/session") {
      if (++sessions === 1) {
        started.resolve();
        await pending.promise;
        return fallback(route);
      }
      return json(route, {
        user: null,
        setupRequired: false,
        authenticationDisabled: false,
        canDisableAuthentication: false,
        password: true,
        oidc: false,
      });
    }
    throw new Error(`Unexpected private request: ${path}`);
  });
  try {
    await page.goto("/activity");
    await started.promise;
    const peer = await context.newPage();
    await peer.goto("/activity");
    await peer.getByLabel("Username").waitFor();
    await peer.evaluate(() => {
      const channel = new BroadcastChannel("trakkin-session:/");
      channel.postMessage("logout");
      channel.close();
    });
    await expect(page.getByLabel("Username")).toBeVisible();
    pending.resolve();
    await expect(page.getByRole("button", { name: "Account", exact: true })).toHaveCount(0);
  } finally {
    pending.resolve();
  }
});

test("sign-in gates the application and expiry clears private views", async ({ page }) => {
  let signedIn = false;
  let expired = false;
  const account = { id: "11111111-1111-4111-8111-111111111111", name: "Reader", admin: false };
  await mockApi(page, async (route) => {
    const request = route.request();
    const path = new URL(request.url()).pathname;
    if (path === "/api/v1/auth/session")
      return json(route, {
        user: signedIn ? account : null,
        setupRequired: false,
        authenticationDisabled: false,
        canDisableAuthentication: false,
        password: true,
        oidc: true,
      });
    if (path === "/api/v1/auth/login") {
      expect(request.method()).toBe("POST");
      const credentials = request.postDataJSON();
      if (credentials.password !== "reader password")
        return apiError(route, 401, "sign_in_required", "Invalid credentials");
      signedIn = true;
      return route.fulfill({ status: 204 });
    }
    expect(signedIn).toBe(true);
    expect(request.headers()["x-trakkin-workspace"]).toBeUndefined();
    expect(request.headers()["x-trakkin-user"]).toBe(account.id);
    if (expired) return apiError(route, 401, "sign_in_required", "Sign in to continue");
    return fallback(route);
  });
  await page.goto("/integrations/connections");
  const signIn = page.getByRole("button", { name: "Sign in", exact: true });
  const password = page.getByLabel("Password");
  await expect(page.getByRole("button", { name: "Sign in with OpenID Connect" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Quick jump" })).toHaveCount(0);
  await page.getByLabel("Username").fill("Reader");
  await password.fill("bad password");
  await signIn.click();
  await expect(page.getByRole("alert")).toContainText("Invalid credentials");
  await expect(password).toHaveValue("");
  await password.fill("reader password");
  await signIn.click();
  const user = page.getByRole("button", { name: "Account", exact: true });
  await expect(user).toHaveText("Reader");
  await expect(page.getByRole("tab", { name: "Providers" })).toHaveCount(0);
  await expect(page.getByRole("tab", { name: "Sources" })).toHaveCount(0);
  await user.click();
  await expect(page.getByRole("menuitem", { name: "Create account" })).toHaveCount(0);
  await expect(page.getByRole("menu").getByRole("separator")).toHaveCount(0);
  await expect(page.getByRole("menu").getByRole("menuitem")).toHaveText(["Sign out"]);
  await page.keyboard.press("Escape");
  expired = true;
  await page.getByRole("button", { name: "Refresh integrations" }).click();
  await expect(signIn).toBeVisible();
  await expect(user).toHaveCount(0);
});
