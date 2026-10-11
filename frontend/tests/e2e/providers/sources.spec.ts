import type { ProviderSourceResponse as ProviderSource } from "$/lib/api/generated/client";
import { communitySourceId, exampleSourceId, communitySource, provider } from "$tests/e2e/providers/fixtures";
import { apiError, fallback, json, mockApi, timestamp } from "$tests/support/api";
import { expect, expectNoHorizontalOverflow, test } from "$tests/support/app";

test("empty sources offer inline creation and preserve the trust requirement", async ({ page }) => {
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (["/api/v1/providers", "/api/v1/provider-sources"].includes(path)) return json(route, []);
    return fallback(route);
  });
  await page.goto("/integrations/sources");
  const empty = page.getByRole("heading", { name: "No provider sources", exact: true }).locator("..");
  await empty.getByRole("button", { name: "Add source", exact: true }).click();
  await expect(page.getByLabel("OCI repository URL")).toBeFocused();
  await page.getByLabel("OCI repository URL").fill("https://registry.example/providers");
  await page.goBack();
  await expect(page.getByRole("heading", { name: "No provider sources", exact: true })).toBeVisible();
  await page.goForward();
  await expect(page.getByLabel("OCI repository URL")).toHaveValue("https://registry.example/providers");
  const submit = page.getByRole("button", { name: "Trust source", exact: true });
  await expect(submit).toBeDisabled();
  await page.getByLabel("I trust this source and allow Trakkin to run its providers.").check();
  await expect(submit).toBeEnabled();
  await page.getByRole("button", { name: "Cancel", exact: true }).click();
  await expect(page.getByRole("button", { name: "Add source", exact: true }).first()).toBeFocused();
  await page.reload();
  await expect(page.getByRole("heading", { name: "No provider sources", exact: true })).toBeVisible();
  await expectNoHorizontalOverflow(page);
});

test("execution trust applies only to the repository that was reviewed", async ({ page }) => {
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (["/api/v1/providers", "/api/v1/provider-sources"].includes(path)) return json(route, []);
    return fallback(route);
  });
  await page.goto("/integrations/sources?add=1");
  const repository = page.getByLabel("OCI repository URL");
  const confirm = page.getByLabel("I trust this source and allow Trakkin to run its providers.");
  const submit = page.getByRole("button", { name: "Trust source", exact: true });
  await repository.fill(communitySource.repositoryUrl);
  await confirm.check();
  await expect(submit).toBeEnabled();
  await repository.fill("https://registry.example/other");
  await expect(submit).toBeDisabled();
});

test("a source can be browsed without trusting it", async ({ page }) => {
  const sources: ProviderSource[] = [];
  let submitted: unknown;
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/providers") return json(route, []);
    if (path !== "/api/v1/provider-sources") return fallback(route);
    if (route.request().method() === "GET") return json(route, sources);
    submitted = route.request().postDataJSON();
    const entry = { ...communitySource, revokedAt: timestamp };
    sources.push(entry);
    return json(route, entry, 201);
  });
  await page.goto("/integrations/sources?add=1");
  await page.getByLabel("OCI repository URL").fill(communitySource.repositoryUrl);
  await page.getByRole("button", { name: "Browse only" }).click();
  await expect(page.getByText("Repository added for browsing")).toBeVisible();
  expect(submitted).toEqual({ repositoryUrl: communitySource.repositoryUrl, trustExecution: false });
  const row = page.getByRole("listitem", { name: communitySource.repositoryUrl });
  const details = row.getByRole("button", { name: "Details", exact: true });
  await expect(details).toHaveAttribute("aria-expanded", "false");
  await details.press("Enter");
  await expect(details).toHaveAttribute("aria-expanded", "true");
  await expect(row.getByText("Disabled since", { exact: false })).toBeVisible();
  await expectNoHorizontalOverflow(page);
});

test("source details show its repository and providers", async ({ page }) => {
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/provider-sources") return json(route, [{ ...communitySource, lastCheckedAt: null }]);
    if (path === "/api/v1/providers")
      return json(route, [provider(), provider({ providerId: `${exampleSourceId}/other`, sourceId: exampleSourceId })]);
    return fallback(route);
  });
  await page.goto("/integrations/sources");
  const row = page.getByRole("listitem", { name: communitySource.repositoryUrl });
  await expect(row.getByText("Trusted", { exact: true })).toBeVisible();
  const chevron = row.getByRole("button", { name: "Details", exact: true });
  await row.click({ position: { x: 10, y: 20 } });
  await expect(chevron).toHaveAttribute("aria-expanded", "true");
  await expect(row.getByText("Last check")).toBeVisible();
  await expect(row.getByText("Never", { exact: true })).toBeVisible();
  await expect(row.getByText("1 discovered \u00b7 1 installed")).toBeVisible();
  await expect(row.getByText(communitySource.id)).toBeVisible();
  await row.getByText("Last check").click();
  await expect(chevron).toHaveAttribute("aria-expanded", "true");
  const title = row.getByRole("button", { name: communitySource.repositoryUrl, exact: true });
  await title.press("Space");
  await expect(chevron).toHaveAttribute("aria-expanded", "false");
  await chevron.click();
  await expect(title).toHaveAttribute("aria-expanded", "true");
});

test("source trust can be revoked and restored without removing installed providers", async ({ page }) => {
  let source: ProviderSource = { ...communitySource };
  const changes: boolean[] = [];
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/provider-sources") return json(route, [source]);
    if (path === "/api/v1/providers") return json(route, [provider()]);
    if (path === `/api/v1/provider-sources/${communitySourceId}/trust`) {
      expect(route.request().method()).toBe("PUT");
      const { trusted } = route.request().postDataJSON() as { trusted: boolean };
      changes.push(trusted);
      source = { ...source, revokedAt: trusted ? null : timestamp };
      return json(route, source);
    }
    return fallback(route);
  });
  await page.goto("/integrations/providers");
  const label = `Allow providers from ${communitySource.repositoryUrl} to run`;
  const trust = page.getByRole("switch", { name: label });
  await page.getByRole("tab", { name: /^Sources/ }).click();
  await expect(trust).toBeChecked();
  await trust.focus();
  await page.keyboard.press("Space");
  await expect.poll(() => changes).toEqual([false]);
  await expect(trust).not.toBeChecked();
  await expect(page.getByRole("button", { name: "Details", exact: true })).toHaveAttribute("aria-expanded", "false");
  await expect(page.getByText("Trust revoked", { exact: true })).toBeVisible();
  await expect(
    page.getByRole("button", { name: `Refresh ${communitySource.repositoryUrl}`, exact: true }),
  ).toBeEnabled();
  await page.getByRole("tab", { name: "Providers", exact: true }).click();
  await expect(page.getByRole("button", { name: "Connect Fixture provider" })).toBeDisabled();
  await expect(page.getByRole("heading", { name: "Fixture provider", exact: true })).toBeVisible();
  await page.getByRole("tab", { name: /^Sources/ }).click();
  await expect(trust).toBeEnabled();
  await trust.click();
  await expect.poll(() => changes).toEqual([false, true]);
  await expect(trust).toBeChecked();
  await expect(
    page.getByRole("button", { name: `Refresh ${communitySource.repositoryUrl}`, exact: true }),
  ).toBeEnabled();
  await expectNoHorizontalOverflow(page);
});

test("a failed trust change preserves the source trust switch", async ({ page }) => {
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/provider-sources") return json(route, [communitySource]);
    if (path === "/api/v1/providers") return json(route, [provider()]);
    if (path === `/api/v1/provider-sources/${communitySourceId}/trust`)
      return json(route, { code: "internal", message: "Trust change failed", fieldProblems: [] }, 500);
    return fallback(route);
  });
  await page.goto("/integrations/providers");
  const trust = page.getByRole("switch", { name: `Allow providers from ${communitySource.repositoryUrl} to run` });
  await page.getByRole("tab", { name: /^Sources/ }).click();
  await trust.click();
  await expect(page.getByRole("alert").filter({ hasText: "Trust change failed" })).toBeVisible();
  await expect(trust).toBeChecked();
  await expect(trust).toBeEnabled();
  await page.getByRole("tab", { name: "Providers", exact: true }).click();
  await expect(page.getByRole("button", { name: "Connect Fixture provider" })).toBeEnabled();
});

test("OCI source refresh exposes errors and can be retried", async ({ page }) => {
  let recoveryAttempts = 0;
  let source = { ...communitySource, lastError: "Registry unavailable" };
  await mockApi(page, async (route) => {
    const url = new URL(route.request().url());
    if (url.pathname === "/api/v1/provider-sources" && route.request().method() === "GET") return json(route, [source]);
    if (url.pathname === "/api/v1/providers" && route.request().method() === "GET") return json(route, []);
    if (
      url.pathname === `/api/v1/provider-sources/${communitySourceId}/refresh` &&
      route.request().method() === "POST"
    ) {
      recoveryAttempts += 1;
      if (recoveryAttempts === 1)
        return json(
          route,
          { code: "provider_source_unavailable", message: "Registry unavailable", fieldProblems: [] },
          502,
        );
      source = { ...source, lastError: "" };
      return json(route, source);
    }
    return fallback(route);
  });
  await page.goto("/integrations/providers");
  await page.getByRole("tab", { name: /^Sources/ }).click();
  const recoveryButton = page.getByRole("button", {
    name: `Refresh ${communitySource.repositoryUrl}`,
    exact: true,
  });
  await recoveryButton.click();
  await expect(page.getByRole("alert").filter({ hasText: "Registry unavailable" }).first()).toBeVisible();
  expect(recoveryAttempts).toBe(1);
  await recoveryButton.click();
  await expect.poll(() => recoveryAttempts).toBe(2);
  await expectNoHorizontalOverflow(page);
});

test("trusting a source lists its providers", async ({ page }) => {
  const repositoryUrl = "https://registry.example/community/providers";
  let sources = [communitySource];
  let trustedSourceRequest: unknown;
  const trust = Promise.withResolvers<void>();
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/providers") return json(route, []);
    if (path !== "/api/v1/provider-sources") return fallback(route);
    if (route.request().method() === "GET") return json(route, sources);
    trustedSourceRequest = route.request().postDataJSON();
    await trust.promise;
    const added: ProviderSource = {
      ...communitySource,
      id: exampleSourceId,
      repositoryUrl,
      availableProviders: [
        { providerId: `${exampleSourceId}/dev.example.calendar`, versions: ["2.2.0", "2.1.0"] },
        { providerId: `${exampleSourceId}/dev.example.contacts`, versions: ["1.0.0"] },
      ],
      lastCheckedAt: null,
    };
    sources = [...sources, added];
    return json(route, added, 201);
  });
  await page.goto("/integrations/providers");
  await page.getByRole("button", { name: "Add source", exact: true }).click();
  await page.getByLabel("OCI repository URL").fill(repositoryUrl);
  await page.getByLabel("I trust this source and allow Trakkin to run its providers.").check();
  await page.getByRole("button", { name: "Trust source", exact: true }).last().click();
  await expect.poll(() => trustedSourceRequest).toEqual({ repositoryUrl, trustExecution: true });
  await page.getByRole("tab", { name: "Providers", exact: true }).click();
  trust.resolve();
  await expect(page.getByText("Repository trusted", { exact: true })).toBeVisible();
  await expect(page).toHaveURL(/\/integrations\/providers$/);
  await expect(page.getByRole("listitem", { name: "dev.example.calendar" })).toBeVisible();
  await page.getByRole("tab", { name: "Sources", exact: true }).click();
  await expect(page.getByText("2 providers", { exact: true })).toBeVisible();
  await expectNoHorizontalOverflow(page);
});

test("shows source failures and keeps removal errors in context", async ({ page }) => {
  const source: ProviderSource = { ...communitySource, lastError: "registry tag discovery timed out" };
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/provider-sources") return json(route, [source]);
    if (path === "/api/v1/providers") return json(route, [provider()]);
    if (path === `/api/v1/provider-sources/${source.id}` && route.request().method() === "DELETE")
      return apiError(route, 409, "provider_conflict", "This source still has installed providers.");
    return fallback(route);
  });
  await page.goto("/integrations/sources");
  await expect(page.getByRole("alert").filter({ hasText: "registry tag discovery timed out" })).toBeVisible();
  await page.getByRole("button", { name: `Remove source ${source.repositoryUrl}` }).click();
  const dialog = page.getByRole("alertdialog");
  await dialog.getByRole("button", { name: "Remove", exact: true }).click();
  await expect(dialog.getByRole("alert")).toContainText("installed providers");
  await expect(dialog).toBeVisible();
  await expectNoHorizontalOverflow(page);
});
