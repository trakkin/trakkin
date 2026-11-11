import { administrator, fallback, json, mockApi } from "$tests/support/api";
import { expect, expectNoHorizontalOverflow, test } from "$tests/support/app";

test("account creation checks the repeated password and returns focus to the create button", async ({ page }) => {
  let attempts = 0;
  await mockApi(page, async (route) => {
    if (new URL(route.request().url()).pathname !== "/api/v1/users") return fallback(route);
    if (route.request().method() === "GET") return json(route, []);
    attempts++;
    expect(route.request().postDataJSON()).toEqual({ username: "Reader", password: "reader password" });
    return route.fulfill({ status: 204 });
  });
  await page.goto("/admin/users");
  const trigger = page.getByRole("button", { name: "Create account", exact: true });
  await trigger.click();
  const dialog = page.getByRole("dialog", { name: "Create account" });
  await expect(dialog.getByLabel("Username")).toBeFocused();
  await dialog.getByLabel("Username").fill(" Reader ");
  await dialog.getByLabel("Password", { exact: true }).fill("reader password");
  const confirm = dialog.getByLabel("Confirm password");
  await confirm.fill("not the same");
  const save = dialog.getByRole("button", { name: "Create account", exact: true });
  await save.click();
  await expect(dialog.getByRole("alert")).toContainText("passwords don't match");
  expect(attempts).toBe(0);
  await confirm.fill("reader password");
  await save.click();
  await expect(dialog).toHaveCount(0);
  await expect(trigger).toBeFocused();
  expect(attempts).toBe(1);
});

test("member actions preserve the owner and confirm destructive changes", async ({ page }) => {
  const owner = {
    id: "owner",
    name: "Owner",
    admin: true,
    activeSessions: 1,
    disabled: false,
    oidc: false,
    password: true,
  };
  const member = { ...owner, id: "reader", name: "Reader", admin: false };
  let users = [owner, member];
  await mockApi(page, async (route) => {
    const request = route.request();
    const path = new URL(request.url()).pathname;
    if (path === "/api/v1/users") return json(route, users);
    if (!path.startsWith("/api/v1/users/reader")) return fallback(route);
    if (path.endsWith("/password")) {
      expect(request.postDataJSON()).toEqual({ password: "replacement" });
      member.activeSessions = 0;
    } else if (path.endsWith("/access")) {
      member.disabled = request.postDataJSON().disabled;
    } else {
      expect(request.method()).toBe("DELETE");
      users = [owner];
    }
    return route.fulfill({ status: 204 });
  });
  await page.goto("/admin/users");
  const reader = page.getByRole("row").filter({ hasText: "Reader" });
  const actions = reader.getByRole("button", { name: "Actions for Reader" });
  await expect(reader.getByRole("cell", { name: "Member" })).toBeVisible();
  await expect(
    page.getByRole("region", { name: "User filters" }).getByRole("button", { name: "Create account" }),
  ).toBeVisible();
  await expect(page.getByRole("button", { name: "Actions for Owner" })).toHaveCount(0);
  await page.getByLabel("Search users").fill("read");
  await expect(page.getByRole("row").filter({ hasText: "Owner" })).toHaveCount(0);
  await reader.getByRole("button", { name: "Reader", exact: true }).click();
  await expect(page.getByText("Active sessions")).toBeVisible();
  await page.getByRole("button", { name: "Close account details" }).click();

  await actions.click();
  await page.getByRole("menuitem", { name: "Reset password" }).click();
  const dialog = page.getByRole("dialog");
  await expect(dialog.getByLabel("Username")).toHaveCount(0);
  await dialog.getByLabel("Password", { exact: true }).fill("replacement");
  await dialog.getByLabel("Confirm password").fill("replacement");
  await dialog.getByRole("button", { name: "Reset password", exact: true }).click();
  await expect(dialog).toHaveCount(0);
  await actions.click();
  await expect(page.getByRole("menuitem", { name: "Sign out everywhere" })).toHaveCount(0);
  await page.getByRole("menuitem", { name: "Disable account" }).click();
  const confirm = page.getByRole("alertdialog");
  await confirm.getByRole("button", { name: "Disable account" }).click();
  await expect(reader.getByText("Disabled", { exact: true })).toBeVisible();
  await expectNoHorizontalOverflow(page);
  await actions.click();
  await page.getByRole("menuitem", { name: "Delete account" }).click();
  await confirm.getByRole("button", { name: "Cancel" }).click();
  await expect(reader).toBeVisible();
  await actions.click();
  await page.getByRole("menuitem", { name: "Delete account" }).click();
  await expect(confirm).toContainText("Delete Reader's account?");
  await confirm.getByRole("button", { name: "Delete account" }).click();
  await expect(reader).toHaveCount(0);
});

test("an administrator changes the password after repeating it", async ({ page }) => {
  await mockApi(page, async (route) => {
    const request = route.request();
    const path = new URL(request.url()).pathname;
    if (path === "/api/v1/users")
      return json(route, [{ ...administrator, password: true, oidc: false, disabled: false, activeSessions: 2 }]);
    if (path === "/api/v1/settings/sign-in/password") {
      expect(request.method()).toBe("PUT");
      expect(request.postDataJSON()).toEqual({
        currentPassword: "previous password",
        password: "replacement password",
      });
      return route.fulfill({ status: 204 });
    }
    return fallback(route);
  });
  await page.goto("/admin/users");
  await page.getByRole("row").getByRole("button", { name: "Alex", exact: true }).click();
  await page.getByRole("dialog").getByRole("button", { name: "Change password" }).click();
  await page.getByLabel("Current password", { exact: true }).fill("previous password");
  await page.getByLabel("New password", { exact: true }).fill("replacement password");
  await page.getByLabel("Confirm password", { exact: true }).fill("mismatch");
  await page.getByRole("dialog").getByRole("button", { name: "Change password" }).click();
  await expect(page.getByRole("alert")).toContainText("don't match");
  await page.getByLabel("Confirm password", { exact: true }).fill("replacement password");
  await page.getByRole("dialog").getByRole("button", { name: "Change password" }).click();
  await expect(page.getByText("Password changed.", { exact: false })).toBeVisible();
  await expect(page.getByRole("dialog")).toHaveCount(0);
});
