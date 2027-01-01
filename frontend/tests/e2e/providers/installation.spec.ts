import type { ProviderResponse as Provider } from "#/lib/api/generated/client.ts";
import { apiError, mockApi } from "#tests/support/api.ts";
import { expect, test } from "#tests/support/app.ts";
import { provider, providerId, providerRelease, providerSource, releaseDigest } from "#tests/support/providers.ts";

test("a trusted source's provider can be installed and connected", async ({ page }) => {
  const trusting = Promise.withResolvers<void>();
  const repositoryUrl = "https://registry.example/community/providers";
  const calendarId = "community/dev.example.calendar";
  const sources = [providerSource()];
  const providers = [provider()];
  await mockApi(page, {
    "GET /provider-sources": () => sources,
    "POST /provider-sources": async ({ body }) => {
      expect(body).toEqual({ repositoryUrl, trustExecution: true, checks: providerSource().checks });
      await trusting.promise;
      const availableProviders = [{ providerId: calendarId, versions: ["2.2.0", "2.1.0"] }];
      sources.push(providerSource({ id: "community", repositoryUrl, availableProviders }));
      return sources[1];
    },
    "GET /provider-sources/*/providers/*/releases/*": ({ params }) =>
      providerRelease({
        providerId: calendarId,
        version: params[2],
        name: "Calendar",
        publisher: "Calendar maintainer",
      }),
    "GET /providers": () => providers,
    "POST /providers": ({ body }) => {
      expect(body).toEqual({
        sourceId: "community",
        providerId: calendarId,
        version: "2.1.0",
        indexDigest: releaseDigest,
        updatePolicy: "automatic",
      });
      providers.push(provider({ ...body, name: "Calendar" }));
      return providers[1];
    },
  });
  await page.goto("/integrations/providers");
  await page.getByRole("button", { name: "Add source", exact: true }).click();
  await page.getByLabel("OCI repository URL").fill(repositoryUrl);
  await page.getByLabel("I trust this source and allow Trakkin to run its providers.").check();
  await page.getByRole("button", { name: "Trust source", exact: true }).last().click();
  await page.getByRole("tab", { name: "Providers", exact: true }).click();
  trusting.resolve();
  await expect(page.getByText("Repository trusted", { exact: true })).toBeVisible();
  await expect(page).toHaveURL(/\/integrations\/providers$/);

  await page.getByRole("button", { name: "Install dev.example.calendar" }).click();
  const review = page.getByRole("dialog", { name: "Preview provider release" });
  await review.getByLabel("Version", { exact: true }).click();
  await page.getByRole("option", { name: "2.1.0" }).click();
  await expect(review.getByRole("heading", { name: "Calendar", exact: true })).toBeVisible();
  await expect(review.getByRole("switch", { name: "Automatic verified updates" })).toBeChecked();
  await review.getByRole("button", { name: "Install provider", exact: true }).click();
  await expect(page.getByRole("button", { name: "Releases for Calendar", exact: true })).toBeVisible();

  await page.getByRole("button", { name: "Create connection", exact: true }).click();
  await expect(page.getByLabel("Provider", { exact: true })).toHaveText("Calendar 2.1.0");
  await expect(page.getByLabel("Connection name")).toBeFocused();
  await page.getByRole("button", { name: "Close new connection", exact: true }).click();
  await page.getByRole("button", { name: "New connection", exact: true }).first().click();
  await expect(page.getByLabel("Provider", { exact: true })).toHaveText("Fixture provider 1.0.0");
});

test("a failed installation keeps the reviewed release and update settings", async ({ page }) => {
  const installing = Promise.withResolvers<void>();
  await mockApi(page, {
    "GET /provider-sources": [providerSource()],
    "GET /provider-sources/*/providers/*/releases/1.1.0": providerRelease({
      version: "1.1.0",
      publisher: "Fixture publisher",
    }),
    "GET /providers": [],
    "POST /providers": async ({ body }) => {
      expect(body).toMatchObject({ version: "1.1.0", indexDigest: releaseDigest, updatePolicy: "pinned" });
      await installing.promise;
      return apiError(409, "provider_conflict", "Release could not be installed");
    },
  });
  await page.goto("/integrations/providers");
  await page.getByRole("button", { name: "Install dev.trakkin.fixture", exact: true }).click();
  const review = page.getByRole("dialog", { name: "Preview provider release" });
  const automatic = review.getByRole("switch", { name: "Automatic verified updates" });
  const pin = review.getByRole("checkbox", { name: "Pin this version and digest" });
  const install = review.getByRole("button", { name: "Install provider", exact: true });
  await expect(automatic).toBeChecked();
  await pin.click();
  await expect(automatic).toBeDisabled();
  await install.click();
  await expect(install).toBeDisabled();
  await expect(review.getByLabel("Version", { exact: true })).toBeDisabled();
  await page.keyboard.press("Escape");
  await expect(review).toBeVisible();
  installing.resolve();
  await expect(review.getByRole("alert")).toHaveText("Release could not be installed");
  await expect(pin).toBeChecked();
  await expect(install).toBeEnabled();
});

test("an installation uses the reviewed release even if an older inspection finishes late", async ({ page }) => {
  const inspecting = Promise.withResolvers<void>();
  const release = Promise.withResolvers<void>();
  let installed: Provider[] = [];
  await mockApi(page, {
    "GET /provider-sources": [providerSource()],
    "GET /provider-sources/*/providers/*/releases/1.1.0": async () => {
      inspecting.resolve();
      await release.promise;
      return providerRelease({ name: "Older review", version: "1.1.0", indexDigest: `sha256:${"1".repeat(64)}` });
    },
    "GET /provider-sources/*/providers/*/releases/1.0.0": providerRelease({ name: "Reviewed release" }),
    "GET /providers": () => installed,
    "POST /providers": ({ body }) => {
      expect(body).toMatchObject({ providerId, version: "1.0.0", indexDigest: releaseDigest });
      installed = [provider()];
      return installed[0];
    },
  });
  await page.goto("/integrations/providers");
  await page.getByRole("button", { name: "Install dev.trakkin.fixture", exact: true }).click();
  await inspecting.promise;
  const review = page.getByRole("dialog", { name: "Preview provider release" });
  const aborted = page.waitForEvent("requestfailed", (request) => request.url().endsWith("/1.1.0"));
  await review.getByLabel("Version", { exact: true }).click();
  await page.getByRole("option", { name: "1.0.0", exact: true }).click();
  await aborted;
  release.resolve();
  await expect(review.getByRole("heading", { name: "Reviewed release" })).toBeVisible();
  await review.getByRole("button", { name: "Install provider", exact: true }).click();
  await expect(review).toBeHidden();
});

test("an incompatible or unverified release can't be installed, even if it is pinned", async ({ page }) => {
  const verificationError = "No valid release attestation from the expected publisher.";
  await mockApi(page, {
    "GET /provider-sources": [providerSource()],
    "GET /provider-sources/*/providers/*/releases/1.1.0": providerRelease({ version: "1.1.0", verificationError }),
    "GET /provider-sources/*/providers/*/releases/1.0.0": providerRelease({
      protocol: "^2.0",
      compatibility: "incompatibleProtocol",
    }),
    "GET /providers": [],
  });
  await page.goto("/integrations/providers");
  await page.getByRole("button", { name: "Install dev.trakkin.fixture", exact: true }).click();
  const review = page.getByRole("dialog");
  const install = review.getByRole("button", { name: "Install provider", exact: true });
  await expect(review.getByText(verificationError)).toBeVisible();
  await expect(install).toBeDisabled();
  await review.getByText("Pin this version and digest").click();
  await expect(install).toBeDisabled();
  await review.getByLabel("Version", { exact: true }).click();
  await page.getByRole("option", { name: "1.0.0", exact: true }).click();
  await expect(review.getByRole("alert").filter({ hasText: /provider protocol \^2\.0/i })).toBeVisible();
  await expect(install).toBeDisabled();
});
