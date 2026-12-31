import { utf8Hex } from "#/lib/api/scalars.ts";
import { apiError, connection, fallback, json, mockApi, source, sourceId } from "#tests/support/api.ts";
import { expect, inspector, test } from "#tests/support/app.ts";
import { catalogEntry, catalogPage } from "#tests/support/catalog.ts";

test("quick jump opens editors from the sidebar and keyboard, and returns focus on escape", async ({ page }) => {
  await mockApi(page, fallback);
  await page.goto("/activity");
  const trigger = page.getByRole("button", { name: "Quick jump", exact: true });
  await trigger.click();
  const dialog = page.getByRole("dialog", { name: "Quick jump" });
  const input = dialog.getByRole("combobox");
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
});

test("quick jump distinguishes unavailable libraries from empty results and retries the current search", async ({
  page,
}) => {
  const directory = Promise.withResolvers<void>();
  let unavailable = true;
  await mockApi(page, async (route) => {
    const { pathname } = new URL(route.request().url());
    if (pathname === "/api/v1/connections") {
      await directory.promise;
      if (unavailable) return apiError(route, 503, "unavailable", "Unavailable");
      return json(route, [{ ...connection, sources: [source] }]);
    }
    if (pathname === `/api/v1/sources/${sourceId}/items`)
      return json(route, catalogPage([catalogEntry("Northstar", "movie/1")]));
    return fallback(route);
  });
  await page.goto("/mappings");
  await page.getByRole("button", { name: "Quick jump" }).click();
  const dialog = page.getByRole("dialog", { name: "Quick jump" });
  const input = dialog.getByRole("combobox");
  await input.fill("north");
  await expect(dialog.getByRole("status")).toBeVisible();
  await expect(dialog.getByText("No results")).toHaveCount(0);
  directory.resolve();
  await expect(dialog.getByRole("alert")).toBeVisible();
  await expect(dialog.getByText("No results")).toHaveCount(0);
  unavailable = false;
  await dialog.getByRole("button", { name: "Retry" }).click();
  await expect(input).toHaveValue("north");
  await expect(input).toBeFocused();
  await expect(dialog.getByRole("option", { name: /Northstar/ })).toBeVisible();
});

test("quick jump searches the active workspace and opens a specific item", async ({ page }) => {
  const entry = catalogEntry("Northstar", "movie/1");
  await mockApi(page, async (route) => {
    const url = new URL(route.request().url());
    if (url.pathname === "/api/v1/connections") return json(route, [{ ...connection, sources: [source] }]);
    if (url.pathname === `/api/v1/sources/${sourceId}/items/${utf8Hex(entry.item.key)}`) return json(route, entry.item);
    if (url.pathname === `/api/v1/sources/${sourceId}/items`) {
      expect(url.searchParams.get("descendants")).toBe("true");
      return json(route, catalogPage([entry]));
    }
    return fallback(route);
  });
  await page.goto("/catalog");
  await page.getByRole("button", { name: "Quick jump" }).click();
  await page.getByRole("dialog").getByRole("combobox").fill("north");
  await page.getByRole("option", { name: /Northstar/ }).click();
  await expect(inspector(page, "Northstar")).toBeVisible();
});

test("onboarding lets you preview any step without changing actual progress", async ({ page }) => {
  await mockApi(page, (route) =>
    new URL(route.request().url()).pathname === "/api/v1/connections" ? json(route, []) : fallback(route),
  );
  await page.goto("/activity");
  const guide = page.getByRole("region", { name: "Get started" });
  const account = guide.getByRole("tab", { name: "Account" });
  await expect(account).toHaveAttribute("aria-selected", "true");
  await expect(guide.getByRole("link", { name: "New connection" })).toHaveAttribute(
    "href",
    "/integrations/connections?create=1",
  );
  await guide.getByRole("tab", { name: "Source" }).click();
  await expect(guide.getByRole("link", { name: "Add source" })).toBeVisible();
  await page.keyboard.press("ArrowRight");
  await expect(guide.getByRole("link", { name: "Browse providers" })).toHaveAttribute(
    "href",
    "/integrations/providers",
  );
  await guide.getByRole("tab", { name: "Libraries" }).click();
  await expect(guide.getByRole("link", { name: "Manage connections" })).toHaveAttribute(
    "href",
    "/integrations/connections",
  );
  await expect(guide.getByText("2 of 5 complete")).toBeVisible();
  await expect(account).toHaveAttribute("aria-current", "step");
});

test("a fresh workspace points to provider setup", async ({ page }) => {
  await mockApi(page, async (route) => {
    if (["/api/v1/connections", "/api/v1/providers"].includes(new URL(route.request().url()).pathname))
      return json(route, []);
    return fallback(route);
  });
  await page.goto("/activity");
  await page.getByRole("region", { name: "Get started" }).getByRole("link", { name: "Add source" }).click();
  await expect(page).toHaveURL(/\/integrations\/sources\?add=1$/);
});

test("quick jump shows the parent of matching titles while other libraries search", async ({ page }) => {
  const delayed = Promise.withResolvers<void>();
  const entry = catalogEntry("First light", "ep1");
  entry.ancestors = [{ key: "series", title: "Northstar" }];
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/connections")
      return json(route, [{ ...connection, sources: [source, { ...source, id: "other" }] }]);
    if (path === "/api/v1/sources/other/items") {
      await delayed.promise;
      return json(route, catalogPage([]));
    }
    if (path === `/api/v1/sources/${sourceId}/items`) return json(route, catalogPage([entry]));
    return fallback(route);
  });
  await page.goto("/catalog");
  await page.getByRole("button", { name: "Quick jump" }).click();
  await page.getByRole("dialog").getByRole("combobox").fill("First light");
  try {
    await expect(page.getByRole("option", { name: /First light.*Northstar/ })).toBeVisible();
  } finally {
    delayed.resolve();
  }
});

test("jumping from a policy draft to pending reviews waits for confirmation", async ({ page }) => {
  await mockApi(page, fallback);
  await page.goto("/activity");
  const jump = async (name: string) => {
    await page.getByRole("button", { name: "Quick jump", exact: true }).click();
    const dialog = page.getByRole("dialog", { name: "Quick jump" });
    await dialog.getByRole("combobox").fill(name);
    await dialog.getByRole("option", { name }).click();
    await expect(dialog).toHaveCount(0);
  };
  await jump("Create policy");
  const name = page.getByRole("textbox", { name: "Policy name" });
  await expect(name).toBeVisible();
  await name.fill("Unfinished policy");
  await jump("Runs awaiting review");
  const discard = page.getByRole("alertdialog");
  await expect(discard).toBeVisible();
  await expect(page).not.toHaveURL(/status=awaiting_review/);
  await discard.getByRole("button", { name: "Discard changes" }).click();
  await expect(page.getByRole("combobox", { name: "Filter runs by status" })).toContainText("Awaiting review");
  await expect(name).toBeHidden();
});
