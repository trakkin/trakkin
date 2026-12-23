import { overview } from "#tests/e2e/admin/fixtures.ts";
import { apiError, configuration, fallback, json, mockApi } from "#tests/support/api.ts";
import { expect, expectNoHorizontalOverflow, test } from "#tests/support/app.ts";

test("updates are checked on request and Logs is available through Quick jump", async ({ page }) => {
  let checks = 0;
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/admin/overview")
      return json(route, { ...overview, latestRelease: checks ? { updateAvailable: true, version: "1.1.0" } : null });
    if (path === "/api/v1/admin/release") {
      expect(route.request().method()).toBe("POST");
      checks++;
      return json(route, { updateAvailable: true, version: "1.1.0" });
    }
    if (path === "/api/v1/logs") return json(route, { entries: [], hasMoreBefore: false, hasMoreAfter: false });
    if (path === "/api/v1/logs/stream")
      return route.fulfill({ status: 200, contentType: "text/event-stream", body: ":ping\n\n" });
    return fallback(route);
  });
  await page.goto("/admin");
  await expect(page.getByText("4 of 4 running")).toBeVisible();
  await expect(page.getByText("Last successful backup · Never")).toBeVisible();
  await expect(page.getByText("Next run · Not scheduled")).toBeVisible();
  expect(checks).toBe(0);
  await page.getByRole("button", { name: "Check for updates" }).click();
  await expect(page.getByText("Version 1.1.0 is available.")).toBeVisible();
  expect(checks).toBe(1);
  await expectNoHorizontalOverflow(page);
  await page.getByRole("button", { name: "Quick jump" }).click();
  await page.getByRole("combobox").fill("logs");
  await page.getByRole("option", { name: "Logs" }).click();
  await expect(page).toHaveURL(/\/admin\/logs$/);
});

test("a failed update check can be retried in the updates row", async ({ page }) => {
  let checks = 0;
  const latestRelease = { updateAvailable: false, version: overview.version };
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/admin/overview")
      return json(route, { ...overview, latestRelease, releaseCheckFailed: checks === 1 });
    if (path === "/api/v1/admin/release") {
      if (++checks === 1) return apiError(route, 502, "unavailable", "Could not check GitHub for updates.");
      return json(route, latestRelease);
    }
    return fallback(route);
  });
  await page.goto("/admin");
  const check = page.getByRole("button", { name: "Check for updates" });
  const retry = page.getByRole("button", { name: "Check failed · Retry" });
  await check.click();
  await expect(retry).toBeEnabled();
  await expect(retry).toHaveAttribute("title", /Could not check GitHub for updates/);
  await expect(page.getByText("Trakkin is up to date.", { exact: false })).toHaveCount(0);
  await expect(page.getByRole("region", { name: "Maintenance" }).getByRole("alert")).toHaveCount(0);
  await expectNoHorizontalOverflow(page);
  await page.reload();
  await retry.click();
  await expect(check).toBeEnabled();
  await expect(page.getByText("Trakkin is up to date.", { exact: false })).toBeVisible();
  expect(checks).toBe(2);
});

test("an external master key disables built-in backups across administration", async ({ page }) => {
  await mockApi(page, async (route) => {
    const url = new URL(route.request().url());
    if (url.pathname === "/api/v1/admin/overview") return json(route, { ...overview, backupsAvailable: false });
    if (url.pathname === "/api/v1/admin/audit") {
      expect(url.searchParams.get("limit")).toBe("5");
      return json(route, []);
    }
    if (url.pathname === "/api/v1/settings/instance") return json(route, { ...configuration, backupsAvailable: false });
    expect(url.pathname).not.toBe("/api/v1/admin/backups");
    return fallback(route);
  });
  await page.goto("/admin");
  const reason = page.getByText("Built-in backups require a locally stored master key.");
  await expect(reason).toBeVisible();
  await expect(page.getByRole("link", { name: "Manage backups" })).toHaveCount(0);
  await page.getByRole("link", { name: "Configuration", exact: true }).click();
  await expect(page.getByRole("region", { name: "Backups" })).toContainText("locally stored master key");
  await expect(page.getByRole("button", { name: "Back up now" })).toHaveCount(0);
  await expectNoHorizontalOverflow(page);
});

test("audit filters and the details drawer lead to logs for the same request", async ({ page }) => {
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
    if (url.pathname === "/api/v1/logs") return json(route, { entries: [], hasMoreBefore: false, hasMoreAfter: false });
    if (url.pathname === "/api/v1/logs/stream")
      return route.fulfill({ status: 200, contentType: "text/event-stream", body: ":ping\n\n" });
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
  await expectNoHorizontalOverflow(page);
  await dialog.getByRole("link", { name: "View related logs" }).click();
  await expect(page.getByLabel("Search logs")).toHaveValue(requestId);
});
