import { apiError, connection, fallback, json, mockApi } from "$tests/support/api";
import { expect, test } from "$tests/support/app";

test("connection renaming keeps focus and recovers from errors", async ({ page }) => {
  await mockApi(page, async (route) => {
    const request = route.request();
    const path = new URL(request.url()).pathname;
    if (path === "/api/v1/connections") return json(route, [{ ...connection, sources: [] }]);
    if (path === `/api/v1/connections/${connection.id}` && request.method() === "PATCH")
      return apiError(route, 409, "invalid_name", "That name is already taken.");
    return fallback(route);
  });
  await page.goto("/integrations/connections");
  const trigger = page.getByRole("button", { name: `Rename ${connection.displayName}` });
  await trigger.click();
  const editor = page.getByRole("dialog", { name: "Rename connection" });
  const name = editor.getByRole("textbox", { name: "Name" });
  await expect(name).toBeFocused();
  await name.fill("Duplicate");
  await name.press("Enter");
  await expect(editor.getByRole("alert")).toHaveText("That name is already taken.");
  await expect(name).toHaveValue("Duplicate");
  await expect(name).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(trigger).toBeFocused();
});
