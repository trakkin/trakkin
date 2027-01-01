import { mockApi } from "#tests/support/api.ts";
import { expect, test } from "#tests/support/app.ts";

test("a new account needs the same password twice and returns focus to its button", async ({ page }) => {
  let creations = 0;
  await mockApi(page, {
    "GET /users": [],
    "POST /users": ({ body }) => {
      creations += 1;
      expect(body).toEqual({ username: "Reader", password: "reader password" });
    },
  });
  await page.goto("/admin/users");
  const trigger = page.getByRole("button", { name: "Create account", exact: true });
  await trigger.click();
  const dialog = page.getByRole("dialog", { name: "Create account" });
  const confirm = dialog.getByLabel("Confirm password");
  const save = dialog.getByRole("button", { name: "Create account", exact: true });
  await expect(dialog.getByLabel("Username")).toBeFocused();
  await dialog.getByLabel("Username").fill(" Reader ");
  await dialog.getByLabel("Password", { exact: true }).fill("reader password");
  await confirm.fill("not the same");
  await save.click();
  await expect(dialog.getByRole("alert")).toContainText("passwords don't match");
  expect(creations).toBe(0);
  await confirm.fill("reader password");
  await save.click();
  await expect(dialog).toHaveCount(0);
  await expect(trigger).toBeFocused();
  expect(creations).toBe(1);
});

test("member accounts can be reset, disabled and deleted, but not the owner's", async ({ page }) => {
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
  await mockApi(page, {
    "GET /users": () => users,
    "PUT /users/reader/password": ({ body }) => {
      expect(body).toEqual({ password: "replacement" });
      member.activeSessions = 0;
    },
    "PUT /users/reader/access": ({ body }) => {
      member.disabled = body.disabled;
    },
    "DELETE /users/reader": () => {
      users = [owner];
    },
  });
  await page.goto("/admin/users");
  const reader = page.getByRole("row").filter({ hasText: "Reader" });
  const act = async (action: string) => {
    await reader.getByRole("button", { name: "Actions for Reader" }).click();
    await page.getByRole("menuitem", { name: action }).click();
  };
  await expect(reader.getByRole("cell", { name: "Member" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Actions for Owner" })).toHaveCount(0);
  await page.getByLabel("Search users").fill("read");
  await expect(page.getByRole("row").filter({ hasText: "Owner" })).toHaveCount(0);

  await act("Reset password");
  const dialog = page.getByRole("dialog");
  await dialog.getByLabel("Password", { exact: true }).fill("replacement");
  await dialog.getByLabel("Confirm password").fill("replacement");
  await dialog.getByRole("button", { name: "Reset password", exact: true }).click();
  await expect(dialog).toHaveCount(0);

  const confirm = page.getByRole("alertdialog");
  await act("Disable account");
  await confirm.getByRole("button", { name: "Disable account" }).click();
  await expect(reader.getByText("Disabled", { exact: true })).toBeVisible();
  await act("Delete account");
  await confirm.getByRole("button", { name: "Cancel" }).click();
  await expect(reader).toBeVisible();
  await act("Delete account");
  await expect(confirm).toContainText("Delete Reader's account?");
  await confirm.getByRole("button", { name: "Delete account" }).click();
  await expect(reader).toHaveCount(0);
});
