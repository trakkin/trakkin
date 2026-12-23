import { fallback, json, mockApi } from "#tests/support/api.ts";
import { expect, expectNoHorizontalOverflow, test } from "#tests/support/app.ts";

test("integration tabs and composers follow browser history and reload", async ({ page }) => {
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (["/api/v1/connections", "/api/v1/providers", "/api/v1/provider-sources"].includes(path)) return json(route, []);
    return fallback(route);
  });
  await page.goto("/");
  await expect(page).toHaveURL(/\/activity$/);
  await expect(page.getByRole("heading", { name: "Activity", exact: true })).toBeVisible();
  if ((page.viewportSize()?.width ?? 0) < 1024) {
    await page.getByRole("button", { name: "Open navigation" }).click();
    await page.getByRole("menuitem", { name: "Integrations", exact: true }).click();
  } else {
    await page.getByRole("link", { name: "Integrations", exact: true }).click();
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
  await page.getByRole("tab", { name: "Providers", exact: true }).click();
  await expect(page).toHaveURL(/\/integrations\/providers$/);
  await page.reload();
  await expect(page.getByRole("heading", { name: "Integrations", exact: true })).toBeVisible();
  await expect(page.getByRole("tab", { name: "Providers", exact: true })).toHaveAttribute("aria-selected", "true");
  await page.getByRole("tab", { name: "Sources", exact: true }).click();
  await expect(page).toHaveURL(/\/integrations\/sources$/);
  await page.goBack();
  await expect(page.getByRole("tab", { name: "Providers", exact: true })).toHaveAttribute("aria-selected", "true");
  await expectNoHorizontalOverflow(page);
});
