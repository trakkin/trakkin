import { apiError, mockApi } from "#tests/support/api.ts";
import { expect, inspector, test } from "#tests/support/app.ts";
import { catalogEntry, catalogPage } from "#tests/support/catalog.ts";
import { connection, library } from "#tests/support/connections.ts";

test(
  "quick jump opens editors by button and by shortcut, and returns focus on Escape",
  { tag: "@firefox" },
  async ({ page }) => {
    await mockApi(page);
    await page.goto("/activity");
    const trigger = page.getByRole("button", { name: "Quick jump", exact: true });
    const dialog = page.getByRole("dialog", { name: "Quick jump" });
    const input = dialog.getByRole("combobox");
    await trigger.click();
    await expect(input).toBeFocused();
    await input.fill("nonexistent");
    await expect(dialog.getByText("No results")).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(dialog).toHaveCount(0);
    await expect(trigger).toBeFocused();
    await page.keyboard.press("Control+k");
    await input.fill("new mapping");
    await expect(dialog.getByRole("option", { name: "New mapping" })).toHaveAttribute("aria-selected", "true");
    await input.press("Enter");
    await expect(page.getByRole("dialog", { name: "New mapping" })).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(page.getByRole("dialog")).toHaveCount(0);
    await page.keyboard.press("Meta+k");
    await input.fill("mapping source");
    await dialog.getByRole("option", { name: "Add mapping source" }).click();
    await expect(page.getByRole("dialog").getByLabel("Git repository URL")).toBeVisible();
  },
);

test("a failed library search is not shown as empty and can be retried", async ({ page }) => {
  const loaded = Promise.withResolvers<void>();
  let available = false;
  await mockApi(page, {
    "GET /connections": async () => {
      await loaded.promise;
      return available ? [connection()] : apiError(503, "unavailable", "Unavailable");
    },
    "GET /sources/*/items": catalogPage([catalogEntry("Northstar", "movie/1")]),
  });
  await page.goto("/mappings");
  await page.getByRole("button", { name: "Quick jump" }).click();
  const dialog = page.getByRole("dialog", { name: "Quick jump" });
  const input = dialog.getByRole("combobox");
  await input.fill("north");
  await expect(dialog.getByRole("status")).toBeVisible();
  await expect(dialog.getByText("No results")).toHaveCount(0);
  loaded.resolve();
  await expect(dialog.getByRole("alert")).toBeVisible();
  await expect(dialog.getByText("No results")).toHaveCount(0);
  available = true;
  await dialog.getByRole("button", { name: "Retry" }).click();
  await expect(input).toHaveValue("north");
  await expect(input).toBeFocused();
  await expect(dialog.getByRole("option", { name: /Northstar/ })).toBeVisible();
});

test("a found item opens with its series while other libraries are still searched", async ({ page }) => {
  const released = Promise.withResolvers<void>();
  const entry = catalogEntry("First light", "ep1");
  entry.ancestors = [{ key: "series", title: "Northstar" }];
  await mockApi(page, {
    "GET /connections": [connection({ sources: [library(), library({ id: "slow" })] })],
    "GET /sources/slow/items": async () => {
      await released.promise;
      return catalogPage([]);
    },
    "GET /sources/*/items": ({ query }) => {
      expect(query.get("descendants")).toBe("true");
      return catalogPage([entry]);
    },
    "GET /sources/*/items/*": entry.item,
  });
  await page.goto("/activity");
  await page.getByRole("button", { name: "Quick jump" }).click();
  await page.getByRole("dialog").getByRole("combobox").fill("First light");
  await page.getByRole("option", { name: /First light.*Northstar/ }).click();
  released.resolve();
  await expect(inspector(page, "First light")).toBeVisible();
});
