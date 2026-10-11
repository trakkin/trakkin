import type { ProviderSourceResponse as ProviderSource } from "$/lib/api/generated/client";
import { communitySourceId, communitySource, provider } from "$tests/e2e/providers/fixtures";
import { fallback, json, mockApi } from "$tests/support/api";
import { expect, expectNoHorizontalOverflow, test } from "$tests/support/app";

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
  const last = catalog.getByRole("listitem", { name: "dev.example.provider-13", exact: true });
  await last.scrollIntoViewIfNeeded();
  await expect(last).toBeInViewport();
  await expect(last.getByText("Available", { exact: true })).toBeVisible();
  await expectNoHorizontalOverflow(page);
});

test("available providers list their versions", async ({ page }) => {
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/provider-sources") return json(route, [communitySource]);
    if (path === "/api/v1/providers") return json(route, []);
    return fallback(route);
  });
  await page.goto("/integrations/providers");
  const row = page.getByRole("listitem", { name: "dev.trakkin.fixture" });
  await row.getByRole("heading").click();
  await expect(row.getByText("Available versions")).toBeVisible();
  await expect(row.getByText("v1.0.0", { exact: true })).toBeVisible();
  await expectNoHorizontalOverflow(page);
});

test("installed providers show their release and can be connected", async ({ page }) => {
  const installed = provider();
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/provider-sources") return json(route, [communitySource]);
    if (path === "/api/v1/providers") return json(route, [installed]);
    if (path === "/api/v1/connections") return json(route, []);
    return fallback(route);
  });
  await page.goto("/integrations/providers");
  const row = page.getByRole("listitem", { name: "Fixture provider", exact: true });
  await row.getByRole("button", { name: "Details", exact: true }).click();
  await expect(row.getByText(installed.indexDigest, { exact: true })).toBeVisible();
  await expectNoHorizontalOverflow(page);
  await row.getByRole("button", { name: "Connect Fixture provider" }).click();
  await expect(page).toHaveURL(
    new RegExp(`/integrations/connections\\?create=1&provider=${encodeURIComponent(installed.providerId)}`),
  );
  await expect(page.getByLabel("Provider", { exact: true })).toHaveText("Fixture provider 1.0.0");
  await expect(page.getByLabel("Connection name")).toBeFocused();
  await page.reload();
  await expect(page.getByLabel("Provider", { exact: true })).toHaveText("Fixture provider 1.0.0");
  await page.getByRole("button", { name: "Close new connection", exact: true }).click();
  await page.reload();
  await expect(page.getByLabel("Connection name")).toHaveCount(0);
});
