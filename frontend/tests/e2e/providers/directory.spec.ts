import type { ProviderSourceResponse as ProviderSource } from "#/lib/api/generated/client.ts";
import { communitySourceId, communitySource } from "#tests/e2e/providers/fixtures.ts";
import { fallback, json, mockApi } from "#tests/support/api.ts";
import { expect, expectNoHorizontalOverflow, test } from "#tests/support/app.ts";

test("keeps large provider directories reachable without nested scrolling or horizontal overflow", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  const sourceWithManyProviders: ProviderSource = {
    ...communitySource,
    availableProviders: Array.from({ length: 14 }, (_, index) => ({
      providerId: `${communitySourceId}/dev.example.provider-${index.toString().padStart(2, "0")}`,
      versions: ["1.0.0"],
    })),
  };
  await mockApi(page, async (route) => {
    const url = new URL(route.request().url());
    if (url.pathname === "/api/v1/provider-sources") return json(route, [sourceWithManyProviders]);
    if (url.pathname === "/api/v1/providers") return json(route, []);
    return fallback(route);
  });

  await page.goto("/integrations/providers");
  const catalog = page.getByRole("list", { name: `Providers from ${communitySource.repositoryUrl}` });
  const lastInstall = catalog.getByRole("button", {
    name: "Install dev.example.provider-13",
    exact: true,
  });
  await lastInstall.scrollIntoViewIfNeeded();
  await expect(lastInstall).toBeInViewport();
  await expect(catalog.getByRole("listitem").last().getByText("Available", { exact: true })).toBeVisible();
  await expectNoHorizontalOverflow(page);
});
