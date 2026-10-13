import type {
  ProviderResponse as Provider,
  ProviderSourceResponse as ProviderSource,
} from "$/lib/api/generated/client";
import {
  communitySourceId,
  exampleSourceId,
  providerId,
  inspectedIndexDigest,
  communitySource,
  provider,
  inspection,
} from "$tests/e2e/providers/fixtures";
import { apiError, fallback, json, mockApi, timestamp } from "$tests/support/api";
import { expect, expectNoHorizontalOverflow, test } from "$tests/support/app";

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

test("a failed installation preserves the reviewed release", async ({ page }) => {
  const install = Promise.withResolvers<void>();
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/provider-sources") return json(route, [communitySource]);
    if (path.endsWith("/releases/1.1.0")) return json(route, inspection({ version: "1.1.0" }));
    if (path === "/api/v1/providers" && route.request().method() === "POST") {
      expect(route.request().postDataJSON()).toMatchObject({
        version: "1.1.0",
        indexDigest: inspectedIndexDigest,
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
  const submit = review.getByRole("button", { name: "Install provider", exact: true });
  await submit.click();
  await expect(submit).toBeDisabled();
  await expect(version).toBeDisabled();
  await page.keyboard.press("Escape");
  await expect(review).toBeVisible();
  install.resolve();
  await expect(review.getByRole("alert")).toHaveText("Release could not be installed");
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

test("installed providers show their release and offer direct actions", async ({ page }) => {
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/provider-sources") return json(route, [communitySource]);
    if (path === "/api/v1/providers") return json(route, [provider()]);
    return fallback(route);
  });
  await page.goto("/integrations/providers");
  const row = page.getByRole("listitem", { name: "Fixture provider", exact: true });
  await expect(row.getByRole("button", { name: "Remove provider Fixture provider" })).toBeVisible();
  await expect(row.getByRole("button", { name: "Connect Fixture provider" })).toBeEnabled();
  const details = row.getByRole("button", { name: "Details", exact: true });
  await expect(details).toHaveAttribute("aria-expanded", "false");
  await details.click();
  await expect(details).toHaveAttribute("aria-expanded", "true");
  await expect(row.getByText(provider().indexDigest, { exact: true })).toBeVisible();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expectNoHorizontalOverflow(page);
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
        }),
      );
    }
    if (url.pathname === "/api/v1/provider-sources" && method === "POST") {
      trustedSourceRequest = route.request().postDataJSON();
      await trustGate;
      const source: ProviderSource = {
        id: exampleSourceId,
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
    });
  await page.getByRole("tab", { name: "Providers", exact: true }).click();
  releaseTrust();
  await expect(page.getByText("Repository trusted", { exact: true })).toBeVisible();
  await expect(page).toHaveURL(/\/integrations\/providers$/);
  await page.getByRole("tab", { name: "Sources", exact: true }).click();
  await expect(page.getByText("2 providers", { exact: true })).toBeVisible();
  expect(trustedSourceRequest).toEqual({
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
  await expect(releaseReview.getByRole("heading", { name: "Calendar", exact: true })).toBeVisible();
  await expect(releaseReview.getByText("Trakkin", { exact: true }).first()).toBeVisible();
  await releaseReview.locator("#confirm-provider-install").click();

  expect(installRequest).toEqual({
    sourceId: exampleSourceId,
    providerId: calendarId,
    version: "2.1.0",
    indexDigest: inspectedIndexDigest,
  });
  const installedCalendarRow = page.getByRole("listitem").filter({ hasText: "Calendar" });
  await expect(installedCalendarRow.getByText("v2.1.0", { exact: true })).toBeVisible();
  await expect(installedCalendarRow.getByText("Installed", { exact: true })).toBeVisible();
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

test("renders durable source failures and keeps removal errors in context", async ({ page }) => {
  const failedSource: ProviderSource = {
    ...communitySource,
    lastError: "registry tag discovery timed out",
  };
  await mockApi(page, async (route) => {
    const url = new URL(route.request().url());
    const method = route.request().method();
    if (url.pathname === "/api/v1/provider-sources") return json(route, [failedSource]);
    if (url.pathname === "/api/v1/providers" && method === "GET") return json(route, [provider()]);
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
  await page.getByRole("button", { name: "Remove provider Fixture provider" }).click();
  const dialog = page.getByRole("alertdialog");
  await dialog.getByRole("button", { name: "Remove", exact: true }).click();

  await expect(dialog.getByRole("alert")).toContainText("saved connections");
  await expect(dialog).toBeVisible();
  await expectNoHorizontalOverflow(page);
});
