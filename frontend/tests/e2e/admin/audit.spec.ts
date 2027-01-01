import { mockApi } from "#tests/support/api.ts";
import { expect, test } from "#tests/support/app.ts";

test("an audit entry shows what changed and leads to the logs of its request", async ({ page }) => {
  const entry = {
    id: 42,
    actor: "Alex",
    action: "Changed session lifetime",
    target: "TRAKKIN_APP_SESSION_LIFETIME",
    resource: "Configuration",
    status: 200,
    occurredAt: 12345,
    previousValue: "24h",
    newValue: "2y",
    requestId: "11111111-2222-4333-8444-555555555555",
  };
  await mockApi(page, {
    "GET /admin/audit": ({ query }) => {
      if (query.get("search") !== "Alex") return { events: [], nextCursor: null };
      if (!query.has("cursor")) {
        return { events: [{ ...entry, id: 47, action: "Signed in" }], nextCursor: 44 };
      }
      expect(query.get("cursor")).toBe("44");
      return { events: [entry], nextCursor: null };
    },
  });
  await page.goto("/admin/audit");
  await page.getByLabel("Search audit history").fill("Alex");
  await page.getByRole("button", { name: "Load older actions" }).click();
  await page.getByRole("button", { name: entry.action }).click();
  const dialog = page.getByRole("dialog");
  await expect(dialog).toContainText("24h");
  await expect(dialog).toContainText("2y");
  await dialog.getByRole("link", { name: "View related logs" }).click();
  await expect(page.getByLabel("Search logs")).toHaveValue(entry.requestId);
});
