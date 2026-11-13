import { overview } from "$tests/e2e/admin/fixtures";
import { fallback, json, mockApi } from "$tests/support/api";
import { expect, expectNoHorizontalOverflow, test } from "$tests/support/app";

test("the overview shows the state of the server", async ({ page }) => {
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/admin/overview") return json(route, overview);
    return fallback(route);
  });
  await page.goto("/admin");
  await expect(page.getByText("4 of 4 running")).toBeVisible();
  await expectNoHorizontalOverflow(page);
});

test("audit filters lead to the details of an action", async ({ page }) => {
  const requestId = "11111111-2222-4333-8444-555555555555";
  await mockApi(page, async (route) => {
    const url = new URL(route.request().url());
    if (url.pathname === "/api/v1/admin/audit") {
      return json(
        route,
        url.searchParams.get("search") === "Alex"
          ? [
              {
                id: 42,
                actor: "Alex",
                action: "Changed session lifetime",
                target: "TRAKKIN_APP_SESSION_LIFETIME",
                resource: "Configuration",
                status: 200,
                occurredAt: 12345,
                previousValue: "24h",
                newValue: "2y",
                requestId,
              },
            ]
          : [],
      );
    }
    return fallback(route);
  });
  await page.goto("/admin/audit");
  await page.getByLabel("Search audit history").fill("Alex");
  const row = page.getByRole("row").filter({ hasText: "Changed session lifetime" });
  await expect(row.getByRole("cell", { name: "TRAKKIN_APP_SESSION_LIFETIME", exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Changed session lifetime" }).click();
  const dialog = page.getByRole("dialog");
  await expect(dialog).toContainText("24h");
  await expect(dialog).toContainText("2y");
  await expect(dialog).toContainText(requestId);
  await expectNoHorizontalOverflow(page);
});
