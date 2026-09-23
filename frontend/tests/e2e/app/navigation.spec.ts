import { fallback, json, mockApi } from "$tests/support/api";
import { expect, expectNoHorizontalOverflow, test } from "$tests/support/app";

test("the connection composer follows browser history and reload", async ({ page }) => {
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (["/api/v1/connections", "/api/v1/providers"].includes(path)) return json(route, []);
    return fallback(route);
  });
  await page.goto("/");
  await expect(page).toHaveURL(/\/catalog$/);
  await expect(page.getByRole("heading", { name: "Catalog", exact: true })).toBeVisible();
  if ((page.viewportSize()?.width ?? 0) < 1024) {
    await page.getByRole("button", { name: "Open navigation" }).click();
    await page.getByRole("menuitem", { name: "Connections", exact: true }).click();
  } else {
    await page.getByRole("link", { name: "Connections", exact: true }).click();
  }
  await expect(page).toHaveURL(/\/integrations\/connections$/);
  await page.getByRole("button", { name: "New connection", exact: true }).first().click();
  const composer = page.getByRole("region", { name: "New connection", exact: true });
  await expect(composer).toBeVisible();
  await page.goBack();
  await expect(composer).toBeHidden();
  await page.goForward();
  await expect(composer).toBeVisible();
  await composer.getByRole("button", { name: "Close new connection", exact: true }).click();
  await page.reload();
  await expect(composer).toBeHidden();
  await expectNoHorizontalOverflow(page);
});
