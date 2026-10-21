import { administrator, apiError, fallback, json, mockApi } from "$tests/support/api";
import { expect, test } from "$tests/support/app";

test("sign-in gates the application and expiry clears private views", async ({ page }) => {
  let signedIn = false;
  let expired = false;
  await mockApi(page, async (route) => {
    const request = route.request();
    const path = new URL(request.url()).pathname;
    if (path === "/api/v1/auth/session")
      return json(route, {
        user: signedIn ? administrator : null,
        setupRequired: false,
        authenticationDisabled: false,
        canDisableAuthentication: false,
        password: true,
        oidc: true,
      });
    if (path === "/api/v1/auth/login") {
      expect(request.method()).toBe("POST");
      const credentials = request.postDataJSON();
      if (credentials.password !== "my test password")
        return apiError(route, 401, "sign_in_required", "Invalid credentials");
      signedIn = true;
      return route.fulfill({ status: 204 });
    }
    expect(signedIn).toBe(true);
    expect(request.headers()["x-trakkin-workspace"]).toBeUndefined();
    expect(request.headers()["x-trakkin-user"]).toBe(administrator.id);
    if (expired) return apiError(route, 401, "sign_in_required", "Sign in to continue");
    return fallback(route);
  });
  await page.goto("/integrations/connections");
  const signIn = page.getByRole("button", { name: "Sign in", exact: true });
  const password = page.getByLabel("Password");
  await expect(page.getByRole("button", { name: "Sign in with OpenID Connect" })).toBeVisible();
  await page.getByLabel("Username").fill("Alex");
  await password.fill("bad password");
  await signIn.click();
  await expect(page.getByRole("alert")).toContainText("Invalid credentials");
  await expect(password).toHaveValue("");
  await password.fill("my test password");
  await signIn.click();
  const user = page.getByRole("button", { name: "Account", exact: true });
  await expect(user).toHaveText("Alex");
  await user.click();
  await expect(page.getByRole("menu").getByRole("menuitem")).toHaveText(["Sign out"]);
  await page.keyboard.press("Escape");
  expired = true;
  await page.getByRole("button", { name: "Refresh integrations" }).click();
  await expect(signIn).toBeVisible();
  await expect(user).toHaveCount(0);
});
