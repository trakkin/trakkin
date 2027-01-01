import { apiError, mockApi, session } from "#tests/support/api.ts";
import { expect, test } from "#tests/support/app.ts";

test(
  "a sign-out in another tab wins over a session check that is still running",
  { tag: "@firefox" },
  async ({ page, context }) => {
    const checking = Promise.withResolvers<void>();
    const checked = Promise.withResolvers<void>();
    let checks = 0;
    await mockApi(context, {
      "GET /auth/session": async () => {
        if (++checks > 1) return session({ user: null });
        checking.resolve();
        await checked.promise;
        return session();
      },
    });
    await page.goto("/activity");
    await checking.promise;
    const other = await context.newPage();
    await other.goto("/activity");
    await other.getByLabel("Username").waitFor();
    await other.evaluate(() => {
      const channel = new BroadcastChannel("trakkin-session:/");
      channel.postMessage("logout");
      channel.close();
    });
    await expect(page.getByLabel("Username")).toBeVisible();
    checked.resolve();
    await expect(page.getByRole("button", { name: "Account", exact: true })).toHaveCount(0);
  },
);

test(
  "the workspace opens after signing in and closes when the session expires",
  { tag: "@firefox" },
  async ({ page }) => {
    const user = { id: "11111111-1111-4111-8111-111111111111", name: "Reader", admin: false };
    let signedIn = false;
    let expired = false;
    await mockApi(page, {
      "GET /auth/session": () => session({ user: signedIn ? user : null, oidc: true }),
      "POST /auth/login": ({ body }) => {
        if (body.password !== "reader password") return apiError(401, "sign_in_required", "Invalid credentials");
        signedIn = true;
      },
      "GET /connections": ({ headers }) => {
        expect(signedIn).toBe(true);
        expect(headers["x-trakkin-user"]).toBe(user.id);
        return expired ? apiError(401, "sign_in_required", "Sign in to continue") : [];
      },
    });
    await page.goto("/integrations/connections");
    const signIn = page.getByRole("button", { name: "Sign in", exact: true });
    const password = page.getByLabel("Password");
    const account = page.getByRole("button", { name: "Account", exact: true });
    await expect(page.getByRole("button", { name: "Sign in with OpenID Connect" })).toBeVisible();
    await expect(page.getByRole("button", { name: "Quick jump" })).toHaveCount(0);
    await page.getByLabel("Username").fill("Reader");
    await password.fill("bad password");
    await signIn.click();
    await expect(page.getByRole("alert")).toContainText("Invalid credentials");
    await expect(password).toHaveValue("");
    await password.fill("reader password");
    await signIn.click();
    await expect(account).toHaveText("Reader");
    await expect(page.getByRole("tab", { name: "Providers" })).toHaveCount(0);
    await account.click();
    await expect(page.getByRole("menu").getByRole("menuitem")).toHaveText(["Sign out"]);
    await page.keyboard.press("Escape");
    expired = true;
    await page.getByRole("button", { name: "Refresh integrations" }).click();
    await expect(signIn).toBeVisible();
    await expect(account).toHaveCount(0);
  },
);
