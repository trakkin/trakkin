import type {
  ProviderResponse as Provider,
  ProviderSourceResponse as ProviderSource,
} from "#/lib/api/generated/client.ts";
import {
  communitySourceId,
  exampleSourceId,
  providerId,
  inspectedIndexDigest,
  installation,
  communitySource,
  provider,
  inspection,
} from "#tests/e2e/providers/fixtures.ts";
import { apiError, fallback, json, mockApi, timestamp } from "#tests/support/api.ts";
import { expect, expectNoHorizontalOverflow, test } from "#tests/support/app.ts";

test("available providers show immediately and inspect releases only on selection", async ({ page }) => {
  const qualifiedId = `${communitySourceId}/dev.example.catalog`;
  let inspections = 0;
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/provider-sources")
      return json(route, [
        { ...communitySource, availableProviders: [{ providerId: qualifiedId, versions: ["0.0.0"] }] },
      ]);
    if (path === "/api/v1/providers") return json(route, []);
    if (path.endsWith("/releases/0.0.0")) {
      inspections += 1;
      return json(route, inspection({ providerId: qualifiedId, version: "0.0.0", name: "Library" }));
    }
    return fallback(route);
  });
  await page.goto("/integrations/providers");
  await expect(page.getByRole("heading", { name: "dev.example.catalog", exact: true })).toBeVisible();
  expect(inspections).toBe(0);
  const row = page.getByRole("listitem", { name: "dev.example.catalog" });
  await row.getByRole("heading").click();
  await expect(row.getByText("Available versions")).toBeVisible();
  expect(inspections).toBe(0);
  await row.getByRole("button", { name: "v0.0.0", exact: true }).click();
  await expect(page.getByRole("dialog").getByText("Library", { exact: true })).toBeVisible();
  expect(inspections).toBe(1);
  await expectNoHorizontalOverflow(page);
});

test("a failed installation preserves the reviewed release and update settings", async ({ page }) => {
  const install = Promise.withResolvers<void>();
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/provider-sources") return json(route, [communitySource]);
    if (path.endsWith("/releases/1.1.0"))
      return json(route, inspection({ version: "1.1.0", publisher: "Fixture publisher" }));
    if (path === "/api/v1/providers" && route.request().method() === "POST") {
      expect(route.request().postDataJSON()).toMatchObject({
        version: "1.1.0",
        indexDigest: inspectedIndexDigest,
        updatePolicy: "pinned",
      });
      await install.promise;
      return apiError(route, 409, "provider_conflict", "Release could not be installed");
    }
    if (path === "/api/v1/providers") return json(route, []);
    return fallback(route);
  });
  await page.goto("/integrations/providers");
  await page.getByRole("button", { name: "Install dev.trakkin.fixture", exact: true }).click();
  const review = page.getByRole("dialog", { name: "Preview provider release" });
  const version = review.getByLabel("Version", { exact: true });
  const automatic = review.getByRole("switch", { name: "Automatic verified updates" });
  const pin = review.getByRole("checkbox", { name: "Pin this version and digest" });
  await expect(automatic).toBeChecked();
  await automatic.click();
  await expect(automatic).not.toBeChecked();
  await pin.click();
  await expect(automatic).toBeDisabled();
  const submit = review.getByRole("button", { name: "Install provider", exact: true });
  await submit.click();
  await expect(submit).toBeDisabled();
  await expect(version).toBeDisabled();
  await page.keyboard.press("Escape");
  await expect(review).toBeVisible();
  install.resolve();
  await expect(review.getByRole("alert")).toHaveText("Release could not be installed");
  await expect(pin).toBeChecked();
  await expect(submit).toBeEnabled();
  await expectNoHorizontalOverflow(page);
});

test("install uses the newer reviewed release even if an older inspection finishes late", async ({ page }) => {
  const oldDigest = `sha256:${"1".repeat(64)}`;
  let releaseOld: () => void = () => {};
  const oldResponse = new Promise<void>((resolve) => {
    releaseOld = resolve;
  });
  let startedOld: () => void = () => {};
  const oldStarted = new Promise<void>((resolve) => {
    startedOld = resolve;
  });
  let finishedOld: () => void = () => {};
  const oldFinished = new Promise<void>((resolve) => {
    finishedOld = resolve;
  });
  let installed: Provider[] = [];
  await mockApi(page, async (route) => {
    const request = route.request();
    const path = new URL(request.url()).pathname;
    if (path === "/api/v1/provider-sources") return json(route, [communitySource]);
    if (path.endsWith("/releases/1.1.0")) {
      startedOld();
      await oldResponse;
      try {
        return await json(route, inspection({ name: "Older review", version: "1.1.0", indexDigest: oldDigest }));
      } finally {
        finishedOld();
      }
    }
    if (path.endsWith("/releases/1.0.0")) return json(route, inspection({ name: "Reviewed release" }));
    if (path === "/api/v1/providers" && request.method() === "POST") {
      expect(request.postDataJSON()).toMatchObject({ providerId, version: "1.0.0", indexDigest: inspectedIndexDigest });
      installed = [provider()];
      return json(route, installed[0], 201);
    }
    if (path === "/api/v1/providers") return json(route, installed);
    return fallback(route);
  });
  await page.goto("/integrations/providers");
  await page.getByRole("button", { name: "Install dev.trakkin.fixture", exact: true }).click();
  await oldStarted;
  const review = page.getByRole("dialog", { name: "Preview provider release" });
  await review.getByLabel("Version", { exact: true }).click();
  await page.getByRole("option", { name: "1.0.0", exact: true }).click();
  await expect(review.getByRole("heading", { name: "Reviewed release" })).toBeVisible();
  releaseOld();
  await oldFinished;
  await expect(review.getByText("Older review")).toHaveCount(0);
  await review.getByRole("button", { name: "Install provider", exact: true }).click();
  await expect(review).toBeHidden();
});

test("copying a release digest reports permission failures and supports retry", async ({ page }) => {
  await page.addInitScript(() => {
    let allowed = false;
    Object.defineProperty(navigator, "clipboard", {
      value: {
        async writeText(text: string) {
          if (!allowed) {
            allowed = true;
            throw new Error("Clipboard access denied");
          }
          document.body.dataset.copied = text;
        },
      },
    });
  });
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/provider-sources") return json(route, [communitySource]);
    if (path === "/api/v1/providers") return json(route, []);
    if (path.endsWith("/releases/1.1.0")) return json(route, inspection({ version: "1.1.0" }));
    return fallback(route);
  });
  await page.goto("/integrations/providers");
  await page.getByRole("button", { name: "Install dev.trakkin.fixture", exact: true }).click();
  const copy = page.getByRole("button", { name: "Copy release digest" });
  await copy.click();
  await expect(copy).toHaveText("Copy failed");
  await copy.click();
  await expect(copy).toHaveText("Copied");
  await expect(page.locator("body")).toHaveAttribute("data-copied", inspectedIndexDigest);
});

test("an incompatible protocol prevents provider installation", async ({ page }) => {
  const qualifiedId = `${communitySourceId}/dev.trakkin.example`;
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/provider-sources")
      return json(route, [
        { ...communitySource, availableProviders: [{ providerId: qualifiedId, versions: ["0.0.0"] }] },
      ]);
    if (path === "/api/v1/providers") return json(route, []);
    if (path.endsWith("/releases/0.0.0")) {
      return json(
        route,
        inspection({
          providerId: qualifiedId,
          version: "0.0.0",
          name: "Example",
          protocol: "^2.0",
          compatibility: "incompatibleProtocol",
        }),
      );
    }
    return fallback(route);
  });
  await page.goto("/integrations/providers");
  await page.getByRole("button", { name: "Install dev.trakkin.example", exact: true }).click();
  const dialog = page.getByRole("dialog");
  await expect(dialog.getByRole("alert").filter({ hasText: /provider protocol \^2\.0/i })).toBeVisible();
  await expect(dialog.getByRole("button", { name: "Install provider", exact: true })).toBeDisabled();
});

test("publisher verification failure cannot be overridden by digest review or pinning", async ({ page }) => {
  const verificationError = "No valid release attestation from the expected publisher.";
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/provider-sources") return json(route, [communitySource]);
    if (path === "/api/v1/providers") return json(route, []);
    if (path.endsWith("/releases/1.1.0")) return json(route, inspection({ version: "1.1.0", verificationError }));
    return fallback(route);
  });
  await page.goto("/integrations/providers");
  await page.getByRole("button", { name: "Install dev.trakkin.fixture", exact: true }).click();
  const dialog = page.getByRole("dialog");
  await expect(dialog.getByText(verificationError)).toBeVisible();
  const install = dialog.getByRole("button", { name: "Install provider", exact: true });
  await expect(install).toBeDisabled();
  await dialog.getByText("Pin this version and digest").click();
  await expect(install).toBeDisabled();
});

test("provider rows expose direct actions and load the current release and history only on expansion", async ({
  page,
}) => {
  const installed = provider({ publisher: "Trusted signer" });
  const reads: string[] = [];
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/provider-sources") return json(route, [communitySource]);
    if (path === "/api/v1/providers") return json(route, [installed]);
    if (path.includes("/releases/")) {
      reads.push(path.split("/").at(-1)!);
      return json(route, inspection({ publisher: installed.publisher, indexDigest: installed.indexDigest }));
    }
    if (path.endsWith("/history")) {
      reads.push("history");
      return json(route, [
        installation({ automatic: true }),
        ...Array.from({ length: 5 }, (_, index) => installation({ version: `0.${9 - index}.0` })),
      ]);
    }
    return fallback(route);
  });
  await page.goto("/integrations/providers");
  const row = page.getByRole("listitem", { name: "Fixture provider", exact: true });
  const releases = row.getByRole("button", { name: "Releases for Fixture provider" });
  await expect(releases).toHaveAttribute("aria-expanded", "false");
  await expect(row.getByRole("button", { name: "Remove provider Fixture provider" })).toBeVisible();
  await expect(row.getByRole("button", { name: "Connect Fixture provider" })).toBeEnabled();
  await expect(row.getByRole("button", { name: "Pin release for Fixture provider" })).toHaveAttribute(
    "aria-pressed",
    "false",
  );
  expect(reads).toEqual([]);
  await releases.click();
  await expect(releases).toHaveAttribute("aria-expanded", "true");
  const current = row.getByRole("region", { name: "Current release" });
  await expect(current.getByText("Verified publisher: Trusted signer")).toBeVisible();
  await expect(current.getByText("Apache-2.0")).toBeVisible();
  await expect(current.getByRole("button", { name: "Replace provider" })).toHaveCount(0);
  const versions = row.getByRole("region", { name: "Version history" });
  await expect(versions.getByRole("listitem")).toHaveCount(5);
  await expect(versions.getByRole("listitem").first()).toContainText("v1.0.0");
  await expect(versions.getByRole("listitem").first()).toContainText("Automatic");
  await versions.getByRole("button", { name: "Show older versions" }).click();
  await expect(versions.getByRole("listitem").last()).toContainText("v0.5.0");
  await expect(versions.getByRole("button", { name: /Switch back/ })).toHaveCount(0);
  await expect(page.getByRole("dialog")).toHaveCount(0);
  expect(reads.sort()).toEqual(["1.0.0", "history"]);
  await expectNoHorizontalOverflow(page);
  await current.getByText("Technical details").click();
  await expect(current.getByText("Installed binary digest")).toBeVisible();
  await expect(releases).toHaveAttribute("aria-expanded", "true");
  await releases.click();
  await expect(current).toHaveCount(0);
  await expect(versions).toHaveCount(0);
});

test("switching back uses the saved copy and keeps a failure in the dialog", async ({ page }) => {
  const saved = { version: "1.0.0", indexDigest: `sha256:${"b".repeat(64)}`, compatible: true };
  let installed = provider({ version: "1.1.0", updatePolicy: "automatic", previousRelease: saved });
  let attempts = 0;
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/provider-sources") return json(route, [communitySource]);
    if (path === "/api/v1/providers") return json(route, [installed]);
    if (path.includes("/releases/")) return json(route, inspection({ version: path.split("/").at(-1)! }));
    if (path.endsWith("/history")) return json(route, [installation()]);
    if (path === `/api/v1/providers/${encodeURIComponent(providerId)}/release`) {
      attempts += 1;
      expect(route.request().method()).toBe("PUT");
      expect(route.request().postDataJSON()).toEqual({ version: saved.version, indexDigest: saved.indexDigest });
      if (attempts === 1)
        return apiError(route, 409, "provider_conflict", "A sync is using this provider. Try again when it ends.");
      installed = provider({ version: saved.version, indexDigest: saved.indexDigest });
      return json(route, installed);
    }
    return fallback(route);
  });
  await page.goto("/integrations/providers");
  await page.getByRole("button", { name: "Releases for Fixture provider" }).click();
  await page.getByRole("button", { name: "Switch back to saved v1.0.0" }).click();
  const dialog = page.getByRole("alertdialog", { name: "Switch back to saved v1.0.0?" });
  await expect(dialog).toContainText("doesn't undo changes to your accounts");
  const submit = dialog.getByRole("button", { name: "Switch version" });
  await submit.click();
  await expect(dialog.getByRole("alert")).toHaveText("A sync is using this provider. Try again when it ends.");
  await expectNoHorizontalOverflow(page);
  await submit.click();
  await expect(dialog).not.toBeVisible();
  expect(attempts).toBe(2);
  await expect(page.getByRole("switch", { name: "Automatic updates for Fixture provider" })).not.toBeChecked();
});

test("any listed version can replace the installed one", async ({ page }) => {
  let installed = provider({ version: "1.1.0" });
  let request: unknown;
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/provider-sources") return json(route, [communitySource]);
    if (path === "/api/v1/providers") return json(route, [installed]);
    if (path.includes("/releases/")) {
      const version = path.split("/").at(-1)!;
      return json(
        route,
        inspection({ version, indexDigest: version === "1.1.0" ? installed.indexDigest : inspectedIndexDigest }),
      );
    }
    if (path.endsWith("/history")) return json(route, [installation()]);
    if (path === `/api/v1/providers/${encodeURIComponent(providerId)}/release`) {
      request = route.request().postDataJSON();
      installed = provider({ indexDigest: inspectedIndexDigest });
      return json(route, installed);
    }
    return fallback(route);
  });
  await page.goto("/integrations/providers");
  await page.getByRole("button", { name: "Releases for Fixture provider" }).click();
  await page.getByRole("button", { name: "Choose another version" }).click();
  const dialog = page.getByRole("dialog");
  await expect(dialog.getByRole("button", { name: "Installed", exact: true })).toBeDisabled();
  await expect(dialog.getByText("turns off automatic updates")).toHaveCount(0);
  await dialog.getByLabel("Version", { exact: true }).click();
  await page.getByRole("option", { name: "1.0.0" }).click();
  await expect(dialog.getByText("turns off automatic updates")).toBeVisible();
  await expect(dialog.getByRole("switch", { name: "Automatic verified updates" })).toHaveCount(0);
  await expectNoHorizontalOverflow(page);
  await dialog.getByRole("button", { name: "Switch to v1.0.0" }).click();
  await expect(dialog).not.toBeVisible();
  expect(request).toEqual({ version: "1.0.0", indexDigest: inspectedIndexDigest });
});

test("a pinned provider keeps its version and an incompatible saved copy can't be used", async ({ page }) => {
  let updatePolicy: Provider["updatePolicy"] = "pinned";
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/provider-sources") return json(route, [communitySource]);
    if (path === "/api/v1/providers")
      return json(route, [
        provider({
          version: "1.1.0",
          updatePolicy,
          previousRelease: { version: "1.0.0", indexDigest: inspectedIndexDigest, compatible: false },
        }),
      ]);
    if (path.includes("/releases/")) return json(route, inspection({ version: path.split("/").at(-1)! }));
    if (path.endsWith("/history")) return json(route, [installation()]);
    return fallback(route);
  });
  await page.goto("/integrations/providers");
  const releases = page.getByRole("button", { name: "Releases for Fixture provider" });
  const back = page.getByRole("button", { name: "Switch back to saved v1.0.0" });
  const choose = page.getByRole("button", { name: "Choose another version" });
  await releases.click();
  await expect(back).toBeDisabled();
  await expect(choose).toBeDisabled();
  await expect(page.getByText("Unpin this release before changing its version.")).toBeVisible();
  updatePolicy = "manual";
  await page.reload();
  await releases.click();
  await expect(back).toBeDisabled();
  await expect(back).toHaveAttribute("title", "This version of Trakkin can't run v1.0.0");
  await expect(choose).toBeEnabled();
});

test("trusts a source and installs a provider before creating a connection", async ({ page }) => {
  const calendarId = `${exampleSourceId}/dev.example.calendar`;
  let sources = [communitySource];
  let providers: Provider[] = [];
  let trustedSourceRequest: unknown;
  let installRequest: unknown;
  let releaseTrust: () => void = () => {};
  const trustGate = new Promise<void>((resolve) => {
    releaseTrust = resolve;
  });
  await mockApi(page, async (route) => {
    const url = new URL(route.request().url());
    const method = route.request().method();
    if (url.pathname === "/api/v1/provider-sources" && method === "GET") return json(route, sources);
    if (url.pathname === "/api/v1/providers" && method === "GET") return json(route, providers);
    if (url.pathname === "/api/v1/connections" && method === "GET") return json(route, []);
    if (url.pathname.includes("/releases/") && method === "GET") {
      return json(
        route,
        inspection({
          providerId: calendarId,
          version: decodeURIComponent(url.pathname.split("/").at(-1) ?? ""),
          name: "Calendar",
          publisher: "Calendar maintainer",
        }),
      );
    }
    if (url.pathname === "/api/v1/provider-sources" && method === "POST") {
      trustedSourceRequest = route.request().postDataJSON();
      await trustGate;
      const source: ProviderSource = {
        checks: communitySource.checks,
        id: exampleSourceId,
        publisher: null,
        repositoryUrl: "https://registry.example/community/providers",
        availableProviders: [
          { providerId: calendarId, versions: ["2.2.0", "2.1.0"] },
          { providerId: `${exampleSourceId}/dev.example.contacts`, versions: ["1.0.0"] },
        ],
        trustedAt: timestamp,
        lastCheckedAt: null,
        lastError: null,
      };
      sources = [...sources, source];
      return json(route, source, 201);
    }
    if (url.pathname === "/api/v1/providers" && method === "POST") {
      installRequest = route.request().postDataJSON();
      const installed = provider({
        providerId: calendarId,
        sourceId: exampleSourceId,
        name: "Calendar",
        version: "2.1.0",
        indexDigest: inspectedIndexDigest,
        updatePolicy: "automatic",
      });
      providers = [provider(), installed];
      return json(route, installed, 201);
    }
    return fallback(route);
  });

  await page.goto("/integrations/providers");
  await page.getByRole("button", { name: "Add source", exact: true }).click();
  await expect(page.getByText("https://registry.example/trakkin/providers", { exact: true })).toBeVisible();
  await page.getByLabel("OCI repository URL").fill("https://registry.example/community/providers");
  await page.getByLabel("I trust this source and allow Trakkin to run its providers.").check();
  await page.getByRole("button", { name: "Trust source", exact: true }).last().click();
  await expect
    .poll(() => trustedSourceRequest)
    .toEqual({
      repositoryUrl: "https://registry.example/community/providers",
      trustExecution: true,
      checks: communitySource.checks,
    });
  await page.getByRole("tab", { name: "Providers", exact: true }).click();
  releaseTrust();
  await expect(page.getByText("Repository trusted", { exact: true })).toBeVisible();
  await expect(page).toHaveURL(/\/integrations\/providers$/);
  await page.getByRole("tab", { name: "Sources", exact: true }).click();
  await expect(page.getByText("2 providers", { exact: true })).toBeVisible();
  expect(trustedSourceRequest).toEqual({
    checks: communitySource.checks,
    trustExecution: true,
    repositoryUrl: "https://registry.example/community/providers",
  });
  await page.getByRole("tab", { name: "Providers", exact: true }).click();

  const calendarRow = page.getByRole("listitem", { name: "dev.example.calendar" });
  const previewButton = calendarRow.getByRole("button", { name: /Install/ });
  await previewButton.click();
  await expect(page.getByRole("dialog", { name: "Preview provider release" })).toBeVisible();
  await page.getByRole("button", { name: "Close provider release review" }).click();
  await previewButton.click();
  const releaseReview = page.getByRole("dialog", { name: "Preview provider release" });
  await releaseReview.getByLabel("Version", { exact: true }).click();
  await page.getByRole("option", { name: "2.1.0" }).click();
  await expect(releaseReview.getByRole("switch", { name: "Automatic verified updates" })).toBeChecked();
  await expect(releaseReview.getByRole("heading", { name: "Calendar", exact: true })).toBeVisible();
  await expect(releaseReview.getByText("Trakkin", { exact: true }).first()).toBeVisible();
  await releaseReview.locator("#confirm-provider-install").click();

  const installedCalendarRow = page.getByRole("listitem").filter({ hasText: "Calendar" });
  await expect(installedCalendarRow.getByText("v2.1.0", { exact: true })).toBeVisible();
  await expect(installedCalendarRow.getByText("Installed", { exact: true })).toBeVisible();
  await expect(installedCalendarRow.getByRole("button", { name: "Releases for Calendar", exact: true })).toBeVisible();
  expect(installRequest).toEqual({
    sourceId: exampleSourceId,
    providerId: calendarId,
    version: "2.1.0",
    indexDigest: inspectedIndexDigest,
    updatePolicy: "automatic",
  });
  await page.getByRole("button", { name: "Create connection", exact: true }).click();
  await expect(page).toHaveURL(
    new RegExp(`/integrations/connections\\?create=1&provider=${encodeURIComponent(calendarId)}`),
  );
  await expect(page.getByLabel("Provider", { exact: true })).toHaveText("Calendar 2.1.0");
  await expect(page.getByLabel("Connection name")).toBeFocused();
  await page.reload();
  await expect(page.getByLabel("Provider", { exact: true })).toHaveText("Calendar 2.1.0");
  await page.getByRole("button", { name: "Close new connection", exact: true }).click();
  await page.reload();
  await expect(page.getByLabel("Connection name")).toHaveCount(0);
  await page.getByRole("button", { name: "New connection", exact: true }).first().click();
  await expect(page.getByLabel("Provider", { exact: true })).toHaveText("Fixture provider 1.0.0");
  await expectNoHorizontalOverflow(page);
});

test("notifies and applies a manual update without creating another installation", async ({ page }) => {
  let providers = [
    provider({
      version: "1.0.0",
      availableUpdate: { version: "1.1.0", discoveredAt: timestamp },
    }),
  ];
  let updateRequest: unknown;
  let releaseUpdate: () => void = () => {};
  const updateGate = new Promise<void>((resolve) => {
    releaseUpdate = resolve;
  });
  await mockApi(page, async (route) => {
    const url = new URL(route.request().url());
    const method = route.request().method();
    if (url.pathname === "/api/v1/provider-sources") return json(route, [communitySource]);
    if (url.pathname === "/api/v1/providers" && method === "GET") return json(route, providers);
    if (url.pathname.includes("/releases/") && method === "GET") {
      return json(route, inspection({ version: "1.1.0" }));
    }
    if (url.pathname === `/api/v1/providers/${encodeURIComponent(providerId)}/release` && method === "PUT") {
      updateRequest = route.request().postDataJSON();
      await updateGate;
      const updated = provider({ version: "1.1.0", availableUpdate: null, publisher: "Trusted signer" });
      providers = [updated];
      return json(route, updated);
    }
    if (url.pathname === `/api/v1/providers/${encodeURIComponent(providerId)}/update-policy` && method === "PUT") {
      const updatePolicy = (route.request().postDataJSON() as { updatePolicy: Provider["updatePolicy"] }).updatePolicy;
      const updated = { ...providers[0], updatePolicy } as Provider;
      providers = [updated];
      return json(route, updated);
    }
    return fallback(route);
  });

  await page.goto("/integrations/providers");
  await expect(
    page
      .getByRole("listitem", { name: "Fixture provider", exact: true })
      .getByText("Update available", { exact: true }),
  ).toBeVisible();
  await page.getByRole("button", { name: "Review update for Fixture provider" }).click();
  await expect(page.getByText("Release digest", { exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Update provider", exact: true }).click();
  await expect.poll(() => updateRequest).toEqual({ version: "1.1.0", indexDigest: inspectedIndexDigest });
  releaseUpdate();

  await expect(page.getByText("Update available", { exact: true })).toHaveCount(0);
  await expect(page.getByText("v1.1.0", { exact: true })).toHaveCount(1);
  const automaticUpdates = page.getByRole("switch", { name: "Automatic updates for Fixture provider" });
  await automaticUpdates.check();
  await expect(automaticUpdates).toBeChecked();
  await page.getByRole("button", { name: "Pin release for Fixture provider", exact: true }).click();
  await expect(automaticUpdates).toBeDisabled();
  const unpin = page.getByRole("button", { name: "Unpin release for Fixture provider", exact: true });
  await expect(unpin).toHaveAttribute("aria-pressed", "true");
  await unpin.click();
  await expect(automaticUpdates).toBeEnabled();
  await expect(automaticUpdates).not.toBeChecked();
  await expect(page.getByRole("button", { name: "Releases for Fixture provider" })).toHaveAttribute(
    "aria-expanded",
    "false",
  );
  await expectNoHorizontalOverflow(page);
});

test("offers an explicit replacement when the current SemVer tag has a new digest", async ({ page }) => {
  let providers = [provider()];
  let updateRequest: unknown;
  await mockApi(page, async (route) => {
    const url = new URL(route.request().url());
    const method = route.request().method();
    if (url.pathname === "/api/v1/provider-sources") return json(route, [communitySource]);
    if (url.pathname === "/api/v1/providers" && method === "GET") return json(route, providers);
    if (url.pathname === `/api/v1/providers/${encodeURIComponent(providerId)}/history` && method === "GET")
      return json(route, [installation()]);
    if (url.pathname.includes("/releases/") && method === "GET") return json(route, inspection());
    if (url.pathname === `/api/v1/providers/${encodeURIComponent(providerId)}/release` && method === "PUT") {
      updateRequest = route.request().postDataJSON();
      const replacement = provider({ indexDigest: inspectedIndexDigest });
      providers = [replacement];
      return json(route, replacement);
    }
    return fallback(route);
  });

  await page.goto("/integrations/providers");
  await page.getByRole("button", { name: "Fixture provider", exact: true }).press("Enter");
  const review = page.getByRole("region", { name: "Current release" });
  await expect(review).toContainText("different digest for this version");
  await expect(review.getByRole("button", { name: "Copy installed digest" })).toBeVisible();
  await expect(review.getByRole("button", { name: "Copy release digest" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Replace provider", exact: true })).toBeEnabled();
  await page.getByRole("button", { name: "Replace provider", exact: true }).click();

  await expect.poll(() => updateRequest).toEqual({ version: "1.0.0", indexDigest: inspectedIndexDigest });
  await expect(page.getByRole("heading", { name: "Fixture provider", exact: true }).first()).toBeVisible();
  await expectNoHorizontalOverflow(page);
});

test("renders durable source and update failures and keeps removal errors in context", async ({ page }) => {
  const failedSource: ProviderSource = {
    ...communitySource,
    lastError: "registry tag discovery timed out",
  };
  const failedProvider = provider({ lastUpdateError: "provider probe failed" });
  await mockApi(page, async (route) => {
    const url = new URL(route.request().url());
    const method = route.request().method();
    if (url.pathname === "/api/v1/provider-sources") return json(route, [failedSource]);
    if (url.pathname === "/api/v1/providers" && method === "GET") return json(route, [failedProvider]);
    if (url.pathname === `/api/v1/providers/${encodeURIComponent(providerId)}` && method === "DELETE") {
      return json(
        route,
        {
          code: "provider_conflict",
          message: "This provider still has saved connections.",
          fieldProblems: [],
        },
        409,
      );
    }
    return fallback(route);
  });

  await page.goto("/integrations/providers");
  await page.getByRole("tab", { name: /^Sources/ }).click();
  await expect(page.getByRole("alert").filter({ hasText: "registry tag discovery timed out" })).toBeVisible();
  await page.getByRole("tab", { name: "Providers", exact: true }).click();
  await expect(page.getByRole("alert").filter({ hasText: "Needs attention" })).toContainText("provider probe failed");
  await page.getByRole("button", { name: "Remove provider Fixture provider" }).click();
  const dialog = page.getByRole("alertdialog");
  await dialog.getByRole("button", { name: "Remove", exact: true }).click();

  await expect(dialog.getByRole("alert")).toContainText("saved connections");
  await expect(dialog).toBeVisible();
  await expectNoHorizontalOverflow(page);
});
