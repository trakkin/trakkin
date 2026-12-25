import { expect, test as base, type Page } from "@playwright/test";

export { expect, type Page };

export const test = base.extend({
  page: async ({ page }, use) => {
    const errors: Error[] = [];
    page.on("pageerror", (error) => errors.push(error));
    await use(page);
    expect(errors).toEqual([]);
  },
});

export async function blockLocalStorage(page: Page) {
  await page.addInitScript(() =>
    Object.defineProperty(window, "localStorage", {
      get() {
        throw new DOMException("Disabled", "SecurityError");
      },
    }),
  );
}

export function inspector(page: Page, title: string) {
  const name = { name: title, exact: true };
  return page.getByRole("complementary", name).or(page.getByRole("dialog", name));
}

export async function expectNoHorizontalOverflow(page: Page) {
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
}
