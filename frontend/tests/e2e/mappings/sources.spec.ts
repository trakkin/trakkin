import type { MappingSourceResponse as MappingSource } from "$/lib/api/generated/client";
import { apiError, fallback, json, mappingSource, mockApi } from "$tests/support/api";
import { expect, expectNoHorizontalOverflow, test } from "$tests/support/app";

test("mapping sources are Git repositories that can be added, checked and removed", async ({ page }) => {
  let sources: MappingSource[] = [];
  let attempts = 0;
  await mockApi(page, async (route) => {
    const request = route.request();
    const path = new URL(request.url()).pathname;
    if (path === "/api/v1/mappings/sources") {
      if (request.method() === "GET") return json(route, sources);
      const body = request.postDataJSON();
      expect(body).toEqual({
        repository: "https://example.com/mappings.git",
        branch: "review/community",
        displayName: "My mirror",
      });
      if (++attempts === 1) return apiError(route, 409, "conflict", "This repository can't be reached");
      sources = [{ ...mappingSource, ...body, id: "mirror" }];
      return json(route, sources[0]);
    }
    if (path === "/api/v1/mappings/sources/mirror/check") {
      sources = [{ ...sources[0], checkedAt: "2030-01-02T04:04:05Z", error: "The branch no longer exists." }];
      return route.fulfill({ status: 204 });
    }
    if (path === "/api/v1/mappings/sources/mirror" && request.method() === "DELETE") {
      sources = [];
      return route.fulfill({ status: 204 });
    }
    return fallback(route);
  });
  await page.goto("/mappings/sources");
  await expect(page.getByRole("heading", { name: "No mapping sources" })).toBeVisible();
  await page.getByRole("button", { name: "Add source" }).click();
  const dialog = page.getByRole("dialog", { name: "Add a mapping source" });
  await dialog.getByLabel("Git repository").fill("https://example.com/mappings.git");
  await expect(dialog.getByLabel("Branch")).toHaveValue("main");
  await dialog.getByLabel("Branch").fill("review/community");
  await dialog.getByLabel("Name").fill("My mirror");
  await dialog.getByRole("button", { name: "Add source" }).click();
  await expect(dialog.getByRole("alert")).toHaveText("This repository can't be reached");
  await expect(dialog.getByLabel("Name")).toHaveValue("My mirror");
  await dialog.getByRole("button", { name: "Add source" }).click();
  await expect(dialog).toHaveCount(0);
  const row = page.getByRole("listitem").filter({ hasText: "My mirror" });
  await expect(row).toContainText("2 mappings at aaaaaaa");
  await row.getByRole("button", { name: "Look for new mappings in My mirror" }).click();
  await expect(row).toContainText("Check failed");
  await expect(row).toContainText("The branch no longer exists.");
  await expectNoHorizontalOverflow(page);
  await row.getByRole("button", { name: "Remove My mirror" }).click();
  await page.getByRole("button", { name: "Remove", exact: true }).click();
  await expect(page.getByRole("heading", { name: "No mapping sources" })).toBeVisible();
});
