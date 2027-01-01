import type { ProviderInstallation as Installation } from "#/lib/api/generated/client.ts";
import { apiError, mockApi } from "#tests/support/api.ts";
import { expect, test } from "#tests/support/app.ts";
import {
  installedDigest,
  provider,
  providerId,
  providerRelease,
  providerSource,
  releaseDigest,
  timestamp,
} from "#tests/support/providers.ts";

function installation(overrides: Partial<Installation> = {}): Installation {
  return {
    version: "1.0.0",
    indexDigest: installedDigest,
    publisher: null,
    automatic: false,
    installedAt: timestamp,
    ...overrides,
  };
}

const listed = {
  "GET /provider-sources": [providerSource()],
  "GET /provider-sources/*/providers/*/releases/*": ({ params }: { params: string[] }) =>
    providerRelease({ version: params[2] }),
  "GET /providers/*/installations": [installation()],
};

test("an installed provider loads its release and version history only when opened", async ({ page }) => {
  let reads = 0;
  await mockApi(page, {
    "GET /provider-sources": [providerSource()],
    "GET /provider-sources/*/providers/*/releases/*": () => {
      reads += 1;
      return providerRelease({ publisher: "Trusted signer", indexDigest: installedDigest });
    },
    "GET /providers": [provider({ publisher: "Trusted signer" })],
    "GET /providers/*/installations": () => {
      reads += 1;
      const older = Array.from({ length: 5 }, (_, index) => installation({ version: `0.${9 - index}.0` }));
      return [installation({ automatic: true }), ...older];
    },
  });
  await page.goto("/integrations/providers");
  const releases = page.getByRole("button", { name: "Releases for Fixture provider" });
  await expect(releases).toBeVisible();
  expect(reads).toBe(0);
  await releases.click();
  const current = page.getByRole("region", { name: "Current release" });
  const versions = page.getByRole("region", { name: "Version history" });
  await expect(current.getByText("Verified publisher: Trusted signer")).toBeVisible();
  await expect(current.getByRole("button", { name: "Replace provider" })).toHaveCount(0);
  await expect(versions.getByRole("listitem").first()).toContainText("Automatic");
  await versions.getByRole("button", { name: "Load older versions" }).click();
  await expect(versions.getByRole("listitem").last()).toContainText("v0.5.0");
  await expect(versions.getByRole("button", { name: /Switch back/ })).toHaveCount(0);
  expect(reads).toBe(2);
  await releases.click();
  await expect(current).toHaveCount(0);
});

test("a switch back uses the saved copy and keeps a failure in the dialog", async ({ page }) => {
  const saved = { version: "1.0.0", indexDigest: installedDigest };
  let installed = provider({
    version: "1.1.0",
    updatePolicy: "automatic",
    previousRelease: { ...saved, compatible: true },
  });
  let attempts = 0;
  await mockApi(page, {
    ...listed,
    "GET /providers": () => [installed],
    "PUT /providers/*/release": ({ body }) => {
      expect(body).toEqual(saved);
      if (++attempts === 1)
        return apiError(409, "provider_conflict", "A sync is using this provider. Try again when it ends.");
      installed = provider(saved);
      return installed;
    },
  });
  await page.goto("/integrations/providers");
  await page.getByRole("button", { name: "Releases for Fixture provider" }).click();
  await page.getByRole("button", { name: "Switch back to saved v1.0.0" }).click();
  const dialog = page.getByRole("alertdialog", { name: "Switch back to saved v1.0.0?" });
  const submit = dialog.getByRole("button", { name: "Switch version" });
  await submit.click();
  await expect(dialog.getByRole("alert")).toHaveText("A sync is using this provider. Try again when it ends.");
  await submit.click();
  await expect(dialog).toBeHidden();
  await expect(page.getByRole("switch", { name: "Automatic updates for Fixture provider" })).not.toBeChecked();
});

test("any listed version can replace the installed one", async ({ page }) => {
  let installed = provider({ version: "1.1.0" });
  await mockApi(page, {
    ...listed,
    "GET /providers": () => [installed],
    "PUT /providers/*/release": ({ body }) => {
      expect(body).toEqual({ version: "1.0.0", indexDigest: releaseDigest });
      installed = provider(body);
      return installed;
    },
  });
  await page.goto("/integrations/providers");
  await page.getByRole("button", { name: "Releases for Fixture provider" }).click();
  await page.getByRole("button", { name: "Choose another version" }).click();
  const dialog = page.getByRole("dialog");
  await dialog.getByLabel("Version", { exact: true }).click();
  await page.getByRole("option", { name: "1.0.0" }).click();
  await expect(dialog.getByText("turns off automatic updates")).toBeVisible();
  await dialog.getByRole("button", { name: "Switch to v1.0.0" }).click();
  await expect(dialog).toBeHidden();
  await expect(page.getByText("v1.0.0", { exact: true }).first()).toBeVisible();
});

test("a pinned provider keeps its version and an incompatible saved copy can't be used", async ({ page }) => {
  const previousRelease = { version: "1.0.0", indexDigest: releaseDigest, compatible: false };
  let pinned = true;
  await mockApi(page, {
    ...listed,
    "GET /providers": () => [
      provider({ version: "1.1.0", updatePolicy: pinned ? "pinned" : "manual", previousRelease }),
    ],
    "PUT /providers/*/update-policy": ({ body }) => {
      pinned = false;
      return provider({ version: "1.1.0", ...body, previousRelease });
    },
  });
  await page.goto("/integrations/providers");
  const back = page.getByRole("button", { name: "Switch back to saved v1.0.0" });
  const choose = page.getByRole("button", { name: "Choose another version" });
  await page.getByRole("button", { name: "Releases for Fixture provider" }).click();
  await expect(back).toBeDisabled();
  await expect(choose).toBeDisabled();
  await page.getByRole("button", { name: "Unpin release for Fixture provider", exact: true }).click();
  await expect(choose).toBeEnabled();
  await expect(back).toBeDisabled();
});

test("a manual update installs the reviewed release and keeps the update settings usable", async ({ page }) => {
  let installed = provider({ availableUpdate: { version: "1.1.0", discoveredAt: timestamp } });
  await mockApi(page, {
    ...listed,
    "GET /providers": () => [installed],
    "PUT /providers/*/release": ({ body, params }) => {
      expect(params).toEqual([providerId]);
      expect(body).toEqual({ version: "1.1.0", indexDigest: releaseDigest });
      installed = provider({ ...body, publisher: "Trusted signer" });
      return installed;
    },
    "PUT /providers/*/update-policy": ({ body }) => {
      installed = { ...installed, ...body };
      return installed;
    },
  });
  await page.goto("/integrations/providers");
  await page.getByRole("button", { name: "Review update for Fixture provider" }).click();
  await page.getByRole("button", { name: "Update provider", exact: true }).click();
  await expect(page.getByText("Update available", { exact: true })).toHaveCount(0);
  await expect(page.getByText("v1.1.0", { exact: true })).toHaveCount(1);
  const automatic = page.getByRole("switch", { name: "Automatic updates for Fixture provider" });
  await automatic.check();
  await expect(automatic).toBeChecked();
  await page.getByRole("button", { name: "Pin release for Fixture provider", exact: true }).click();
  await expect(automatic).toBeDisabled();
  await page.getByRole("button", { name: "Unpin release for Fixture provider", exact: true }).click();
  await expect(automatic).toBeEnabled();
  await expect(automatic).not.toBeChecked();
});

test("a new digest for the installed version is replaced only on request", async ({ page }) => {
  let installed = provider();
  await mockApi(page, {
    ...listed,
    "GET /providers": () => [installed],
    "PUT /providers/*/release": ({ body }) => {
      expect(body).toEqual({ version: "1.0.0", indexDigest: releaseDigest });
      installed = provider(body);
      return installed;
    },
  });
  await page.goto("/integrations/providers");
  await page.getByRole("button", { name: "Fixture provider", exact: true }).press("Enter");
  const replace = page.getByRole("button", { name: "Replace provider", exact: true });
  await expect(page.getByRole("region", { name: "Current release" })).toContainText(
    "different digest for this version",
  );
  await replace.click();
  await expect(replace).toHaveCount(0);
});

test("a provider that is still in use stays installed and the dialog says why", async ({ page }) => {
  await mockApi(page, {
    "GET /provider-sources": [providerSource()],
    "GET /providers": [provider({ lastUpdateError: "The last update could not start." })],
    "DELETE /providers/*": apiError(409, "provider_conflict", "This provider still has saved connections."),
  });
  await page.goto("/integrations/providers");
  await expect(page.getByRole("alert")).toContainText("The last update could not start.");
  await page.getByRole("button", { name: "Remove provider Fixture provider" }).click();
  const dialog = page.getByRole("alertdialog");
  await dialog.getByRole("button", { name: "Remove provider" }).click();
  await expect(dialog.getByRole("alert")).toHaveText("This provider still has saved connections.");
  await dialog.getByRole("button", { name: "Cancel" }).click();
  await expect(page.getByRole("heading", { name: "Fixture provider", exact: true })).toBeVisible();
});
