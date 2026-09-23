import { fallback, mockApi } from "$tests/support/api";
import { expect, expectNoHorizontalOverflow, test } from "$tests/support/app";

test("the app opens the catalog and links to every page", async ({ page }) => {
  await mockApi(page, fallback);
  await page.goto("/");
  await expect(page).toHaveURL(/\/catalog$/);
  await expect(page.getByRole("heading", { name: "Catalog", exact: true })).toBeVisible();
  for (const name of ["Synchronization", "Mappings", "Connections"]) {
    if ((page.viewportSize()?.width ?? 0) < 1024) {
      await page.getByRole("button", { name: "Open navigation" }).click();
      await page.getByRole("menuitem", { name, exact: true }).click();
    } else {
      await page.getByRole("link", { name, exact: true }).click();
    }
    await expect(page.getByRole("heading", { name, exact: true })).toBeVisible();
    await expectNoHorizontalOverflow(page);
  }
});
