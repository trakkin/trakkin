import { destination, mainLibrary, policy, trackingLibrary } from "$tests/e2e/synchronization/fixtures";
import { apiError, connection, fallback, json, mockApi, source, sourceId } from "$tests/support/api";
import { expect, expectNoHorizontalOverflow, test } from "$tests/support/app";

test("policy deletion confirms, keeps errors in context and restores keyboard focus", async ({ page }) => {
  let attempts = 0;
  const deletion = Promise.withResolvers<void>();
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/connections") return json(route, []);
    if (path === "/api/v1/sync/policies") return json(route, attempts < 2 ? [policy] : []);
    if (path === `/api/v1/sync/policies/${policy.id}` && route.request().method() === "DELETE") {
      if (++attempts === 1) return apiError(route, 409, "conflict", "Another run is in progress");
      await deletion.promise;
      return route.fulfill({ status: 204 });
    }
    return fallback(route);
  });
  await page.goto("/synchronization");
  const trigger = page
    .getByRole("region", { name: "Synchronization policies" })
    .getByRole("button", { name: "Delete policy" });
  await trigger.click();
  const dialog = page.getByRole("alertdialog", { name: "Delete policy?" });
  await expect(dialog).toContainText(policy.displayName);
  const cancel = dialog.getByRole("button", { name: "Cancel" });
  await cancel.click();
  await expect(trigger).toBeFocused();
  expect(attempts).toBe(0);
  await trigger.press("Enter");
  const confirm = dialog.getByRole("button", { name: "Delete policy" });
  await confirm.click();
  await expect(dialog.getByRole("alert")).toHaveText("Another run is in progress");
  await confirm.click();
  await expect(cancel).toBeDisabled();
  await expect(confirm).toHaveAttribute("aria-busy", "true");
  deletion.resolve();
  await expect(dialog).toBeHidden();
  await expect(page.getByRole("heading", { name: "No policies yet" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Create policy" })).toBeFocused();
});

test("a policy copies from one library to another by hand or on an interval", async ({ page }) => {
  let saved: unknown;
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/connections")
      return json(route, [
        {
          ...connection,
          sources: [
            { ...source, displayName: mainLibrary },
            { ...source, id: destination, displayName: trackingLibrary },
          ],
        },
      ]);
    if (path === "/api/v1/sync/policies") {
      if (route.request().method() === "GET") return json(route, saved ? [policy] : []);
      saved = route.request().postDataJSON();
      return json(route, policy);
    }
    return fallback(route);
  });
  await page.goto("/synchronization");
  await page.getByRole("button", { name: "Create policy" }).click();
  const dialog = page.getByRole("dialog", { name: "Create a policy" });
  const save = dialog.getByRole("button", { name: "Save" });
  await dialog.getByLabel("Name").fill("Library merge");
  await dialog.getByLabel("From").selectOption({ label: `${connection.displayName} \u00b7 ${mainLibrary}` });
  await expect(save).toBeDisabled();
  await dialog.getByLabel("To").selectOption({ label: `${connection.displayName} \u00b7 ${trackingLibrary}` });
  await expect(dialog.getByRole("switch", { name: "Review changes before they are written" })).toBeChecked();
  await dialog.getByRole("switch", { name: "Run on a schedule" }).click();
  await dialog.getByLabel("Minutes between runs").fill("360");
  await save.click();
  await expect(dialog).toHaveCount(0);
  expect(saved).toEqual({
    displayName: "Library merge",
    source: sourceId,
    destination,
    requiresReview: true,
    intervalMinutes: 360,
  });
  await expect(page.getByRole("heading", { name: policy.displayName })).toBeVisible();
  await expectNoHorizontalOverflow(page);
});
