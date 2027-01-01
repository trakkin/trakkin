import { mockApi } from "#tests/support/api.ts";
import { expect, test } from "#tests/support/app.ts";

test(
  "pages, tabs and open forms follow the browser history",
  { tag: ["@firefox", "@mobile"] },
  async ({ page, isMobile }) => {
    await mockApi(page);
    await page.goto("/");
    await expect(page).toHaveURL(/\/activity$/);
    if (isMobile) {
      await page.getByRole("button", { name: "Open navigation" }).click();
      await page.getByRole("menuitem", { name: "Integrations", exact: true }).click();
    } else {
      await page.getByRole("link", { name: "Integrations", exact: true }).click();
    }
    await expect(page).toHaveURL(/\/integrations\/connections$/);
    const composer = page.getByRole("region", { name: "New connection", exact: true });
    const providers = page.getByRole("tab", { name: "Providers", exact: true });
    await page.getByRole("button", { name: "New connection", exact: true }).first().click();
    await expect(composer).toBeVisible();
    await page.goBack();
    await expect(composer).toBeHidden();
    await page.goForward();
    await expect(composer).toBeVisible();
    await composer.getByRole("button", { name: "Close new connection", exact: true }).click();
    await providers.click();
    await expect(page).toHaveURL(/\/integrations\/providers$/);
    await page.reload();
    await expect(providers).toHaveAttribute("aria-selected", "true");
    await page.getByRole("tab", { name: "Sources", exact: true }).click();
    await expect(page).toHaveURL(/\/integrations\/sources$/);
    await page.goBack();
    await expect(providers).toHaveAttribute("aria-selected", "true");
  },
);
