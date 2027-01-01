import { apiError, mockApi } from "#tests/support/api.ts";
import { expect, test } from "#tests/support/app.ts";
import { connection } from "#tests/support/connections.ts";
import {
  installedDigest,
  provider,
  providerRelease,
  providerSource,
  providerSourceId,
  releaseDigest,
} from "#tests/support/providers.ts";

const publishedId = "org.example.library";
const providerId = `${providerSourceId}/${publishedId}`;

test("a provider that isn't installed is reviewed and installed while connecting", async ({ page }) => {
  const other = `${providerSourceId}/org.example.catalog`;
  await mockApi(page, {
    "GET /providers": [],
    "GET /provider-sources": [
      providerSource({
        availableProviders: [
          { providerId: other, versions: ["1.0.0"] },
          { providerId, versions: ["1.0.0"] },
        ],
      }),
    ],
    "GET /provider-sources/*/providers/*/releases/1.0.0": ({ params }) => providerRelease({ providerId: params[1] }),
    "POST /providers": ({ body }) => {
      expect(body).toMatchObject({
        sourceId: providerSourceId,
        providerId,
        version: "1.0.0",
        updatePolicy: "manual",
        indexDigest: releaseDigest,
      });
      return provider({ providerId });
    },
    "POST /connections": ({ body }) => {
      expect(body).toMatchObject({ providerId, displayName: "My library" });
      return connection(body);
    },
  });
  await page.goto("/integrations/connections?create=1");
  const choice = page.getByRole("combobox", { name: "Provider", exact: true });
  await expect(choice).toHaveText("org.example.catalog");
  await choice.click();
  await page.getByRole("option", { name: publishedId, exact: true }).click();
  await expect(page.getByText(/Publisher not verified/)).toBeVisible();
  await expect(page.getByText(releaseDigest, { exact: true })).toBeVisible();
  await expect(page.getByRole("switch", { name: "Automatic verified updates" })).toBeDisabled();
  await page.getByLabel("Connection name").fill("My library");
  await page.getByRole("button", { name: "Continue", exact: true }).click();
  await expect(page.getByText("My library", { exact: true })).toBeVisible();
});

test("a concurrent installation can't replace the release reviewed for a connection", async ({ page }) => {
  let installed = false;
  let writes = 0;
  await mockApi(page, {
    "GET /providers": () => (installed ? [provider({ providerId, indexDigest: installedDigest })] : []),
    "GET /provider-sources": [providerSource({ availableProviders: [{ providerId, versions: ["1.0.0"] }] })],
    "GET /provider-sources/*/providers/*/releases/1.0.0": providerRelease({
      providerId,
      publisher: "Fixture publisher",
    }),
    "POST /*": () => {
      writes += 1;
      return apiError(500, "unexpected", "Unexpected write");
    },
  });
  await page.goto("/integrations/connections?create=1");
  await expect(page.getByText(releaseDigest, { exact: true })).toBeVisible();
  await expect(page.getByRole("switch", { name: "Automatic verified updates" })).toBeChecked();
  await page.getByLabel("Connection name").fill("Test");
  installed = true;
  await page.getByRole("button", { name: "Continue", exact: true }).click();
  await expect(page.getByText(/A different release has been installed/)).toBeVisible();
  expect(writes).toBe(0);
});

test("a name typed while a connection is being created stays in the form", async ({ page }) => {
  const requested = Promise.withResolvers<void>();
  const created = Promise.withResolvers<void>();
  await mockApi(page, {
    "POST /connections": async () => {
      requested.resolve();
      await created.promise;
      return connection({ sources: [] });
    },
  });
  await page.goto("/integrations/connections?create=1");
  const name = page.getByLabel("Connection name");
  await name.fill("Fixture account");
  await page.getByRole("button", { name: "Continue" }).click();
  await requested.promise;
  await name.fill("Next connection draft");
  created.resolve();
  await expect(page.getByRole("button", { name: "Expand Fixture account" }).first()).toBeVisible();
  await expect(name).toHaveValue("Next connection draft");
  await expect(page.getByRole("button", { name: "Continue" })).toBeEnabled();
});
