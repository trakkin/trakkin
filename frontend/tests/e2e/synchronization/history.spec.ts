import type { Run } from "#/lib/api/generated/client.ts";
import { mockApi } from "#tests/support/api.ts";
import { expect, test } from "#tests/support/app.ts";
import { policy, policyId, run } from "#tests/support/synchronization.ts";

test("automatic runs appear and finish without a refresh", async ({ page }) => {
  await page.clock.install();
  let runs: Run[] = [];
  await mockApi(page, { "GET /sync/runs": () => ({ runs }) });
  await page.goto("/synchronization");
  const history = page.getByRole("region", { name: "Run history" });
  await expect(history.getByRole("heading", { name: "No runs yet" })).toBeVisible();
  runs = [run({ name: "Evening sync", status: "planning" })];
  await page.clock.fastForward(16_000);
  await expect(history.getByRole("button", { name: /Evening sync.*Planning/ })).toBeVisible();
  runs = [run({ name: "Evening sync", status: "completed" })];
  await page.clock.fastForward(3_000);
  await expect(history.getByRole("button", { name: /Evening sync.*Completed/ })).toBeVisible();
});

test("a policy's run history stays filtered after a reload until the filters are cleared", async ({ page }) => {
  const queries: URLSearchParams[] = [];
  await mockApi(page, {
    "GET /sync/policies": [policy()],
    "GET /sync/runs": ({ query }) => {
      queries.push(query);
      return { runs: [run()] };
    },
  });
  await page.goto("/synchronization");
  await page.getByRole("link", { name: "Run history for Library merge" }).click();
  const policies = page.getByRole("button", { name: /^Policies/ });
  const status = page.getByRole("combobox", { name: "Filter runs by status" });
  await expect(policies).toHaveAttribute("aria-expanded", "false");
  await expect.poll(() => queries.at(-1)?.get("policyId")).toBe(policyId);
  await status.click();
  await page.getByRole("option", { name: "Awaiting review" }).click();
  await expect(page).toHaveURL(/status=awaiting_review/);
  await page.reload();
  await expect(status).toContainText("Awaiting review");
  await expect(page.getByRole("combobox", { name: "Filter runs by policy" })).toContainText("Library merge");
  await page.getByRole("button", { name: "Clear run filters" }).click();
  await expect.poll(() => queries.at(-1)?.toString()).toBe("");
});

test("a new filter cancels the previous request and keeps its own results", async ({ page }) => {
  const released = Promise.withResolvers<void>();
  const older = run({ id: "older", name: "Older run", status: "completed" });
  await mockApi(page, {
    "GET /sync/runs": async ({ query }) => {
      if (query.get("status") === "awaiting_review") {
        await released.promise;
        return { runs: [] };
      }
      if (query.get("status") === "completed" || query.has("cursor")) return { runs: [older] };
      return { runs: [run({ findingCount: 2_051 })], nextCursor: "older" };
    },
  });
  await page.goto("/synchronization");
  const history = page.getByRole("region", { name: "Run history" });
  const latest = history.getByRole("button", { name: /Library merge/ });
  await expect(latest).toContainText("2,051 findings");
  await history.getByRole("button", { name: "Load older runs" }).click();
  await expect(history.getByRole("button", { name: /Older run/ })).toBeVisible();
  const status = history.getByRole("combobox", { name: "Filter runs by status" });
  const aborted = page.waitForEvent("requestfailed", (request) => request.url().includes("status=awaiting_review"));
  await status.click();
  await page.getByRole("option", { name: "Awaiting review", exact: true }).click();
  await status.click();
  await page.getByRole("option", { name: "Completed", exact: true }).click();
  await aborted;
  released.resolve();
  await expect(history.getByRole("button", { name: /Older run/ })).toBeVisible();
  await expect(latest).toHaveCount(0);
});
