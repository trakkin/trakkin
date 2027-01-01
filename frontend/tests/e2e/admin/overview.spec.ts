import { apiError, mockApi } from "#tests/support/api.ts";
import { expect, test } from "#tests/support/app.ts";

const overview = {
  attention: [],
  releaseCheckFailed: false,
  pendingRestart: false,
  version: "1.0.0",
  uptimeSeconds: 3650,
  embedded: true,
  databaseBytes: 1024,
  totalBytes: 4096,
  availableBytes: 2048,
  workers: 4,
  runningWorkers: 4,
};

test("updates are checked only on request and a failed check can be retried", async ({ page }) => {
  const release = { updateAvailable: true, version: "1.1.0" };
  let checks = 0;
  await mockApi(page, {
    "GET /admin/overview": () => ({
      ...overview,
      latestRelease: checks > 1 ? release : null,
      releaseCheckFailed: checks === 1,
    }),
    "POST /admin/release": () =>
      ++checks === 1 ? apiError(502, "unavailable", "Could not check GitHub for updates.") : release,
  });
  await page.goto("/admin");
  await expect(page.getByText("4 of 4 running")).toBeVisible();
  expect(checks).toBe(0);
  await page.getByRole("button", { name: "Check for updates" }).click();
  const failure = page.getByRole("region", { name: "Maintenance" }).getByRole("alert");
  await expect(failure).toContainText("Couldn't check GitHub for updates.");
  await failure.getByRole("button", { name: "Retry" }).click();
  await expect(page.getByText("Version 1.1.0 is available.")).toBeVisible();
  expect(checks).toBe(2);
});
