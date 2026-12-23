import type { ProviderSourceResponse as ProviderSource } from "#/lib/api/generated/client.ts";
import {
  communitySourceId,
  exampleSourceId,
  communitySource,
  currentHistory,
  inspection,
  provider,
  providerId,
} from "#tests/e2e/providers/fixtures.ts";
import { fallback, json, mockApi, timestamp } from "#tests/support/api.ts";
import { expect, expectNoHorizontalOverflow, test } from "#tests/support/app.ts";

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

test("execution trust applies only to the repository and publisher that were reviewed", async ({ page }) => {
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (["/api/v1/providers", "/api/v1/provider-sources"].includes(path)) return json(route, []);
    return fallback(route);
  });
  await page.goto("/integrations/sources?add=1");
  const repository = page.getByLabel("OCI repository URL");
  const method = page.getByRole("combobox", { name: "Verification method" });
  const confirm = page.getByLabel("I trust this source and allow Trakkin to run its providers.");
  const submit = page.getByRole("button", { name: "Trust source", exact: true });
  await repository.fill(communitySource.repositoryUrl);
  await method.click();
  await page.getByRole("option", { name: "Sigstore identity" }).click();
  await page.getByLabel("OIDC issuer").fill("https://issuer.example");
  const identity = page.getByLabel("Certificate identities");
  await identity.fill("https://publisher.example/release");
  await confirm.check();
  await expect(submit).toBeEnabled();
  await identity.fill("https://publisher.example/other");
  await expect(submit).toBeDisabled();
  await confirm.check();
  await method.click();
  await page.getByRole("option", { name: "Manual digest approval" }).click();
  await expect(submit).toBeDisabled();
  await confirm.check();
  await repository.fill("https://registry.example/other");
  await expect(submit).toBeDisabled();
});

for (const publisher of [
  {
    method: "keyless",
    issuer: "https://token.actions.githubusercontent.com",
    identities: [
      "https://github.com/example/books/.github/workflows/build.yaml@refs/heads/main",
      "https://github.com/example/books/.github/workflows/next.yaml@refs/heads/main",
    ],
  },
  { method: "publicKey", pem: "-----BEGIN PUBLIC KEY-----\nfixture\n-----END PUBLIC KEY-----" },
] as const) {
  test(`one ${publisher.method} publisher covers a source independently of execution trust`, async ({ page }) => {
    const sources: ProviderSource[] = [];
    let submitted: unknown;
    await mockApi(page, async (route) => {
      const path = new URL(route.request().url()).pathname;
      if (path === "/api/v1/providers") return json(route, []);
      if (path !== "/api/v1/provider-sources") return fallback(route);
      if (route.request().method() === "GET") return json(route, sources);
      const body = route.request().postDataJSON();
      submitted = body;
      const entry = { ...communitySource, revokedAt: timestamp, publisher: body.publisher, checks: body.checks };
      sources.push(entry);
      return json(route, entry, 201);
    });
    await page.goto("/integrations/sources?add=1");
    await page.getByLabel("OCI repository URL").fill(communitySource.repositoryUrl);
    const method = page.getByRole("combobox", { name: "Verification method" });
    const browse = page.getByRole("button", { name: "Browse only" });
    await expect(method).toHaveText("Manual digest approval");
    await method.click();
    await page.getByRole("option", { name: "Sigstore identity" }).click();
    await expect(page.getByLabel("Provider ID", { exact: true })).toHaveCount(0);
    if (publisher.method === "keyless") {
      await page.getByLabel("OIDC issuer").fill(publisher.issuer);
      await browse.click();
      await expect(page.getByRole("alert")).toContainText("at least one certificate identity");
      const identities = page.getByLabel("Certificate identities");
      await identities.fill([publisher.identities[0], publisher.identities[0]].join("\n"));
      await browse.click();
      await expect(page.getByRole("alert")).toContainText("distinct certificate identities");
      await identities.fill(publisher.identities.join("\n"));
    } else {
      await method.click();
      await page.getByRole("option", { name: "Public key (PEM)" }).click();
      await expect(page.getByLabel("OIDC issuer")).toHaveCount(0);
      await browse.click();
      await expect(page.getByRole("alert")).toContainText("public key");
      await page.getByLabel("Publisher public key (PEM)").fill(publisher.pem);
    }
    expect(submitted).toBeUndefined();
    await expectNoHorizontalOverflow(page);
    const interval = page.getByRole("spinbutton", { name: "Check interval (minutes)" });
    await interval.fill("0");
    await browse.click();
    await expect(interval).not.toHaveJSProperty("validationMessage", "");
    await interval.fill("90");
    await browse.click();
    await expect(page.getByText("Repository added for browsing")).toBeVisible();
    expect(submitted).toEqual({
      checks: { enabled: true, intervalMinutes: 90 },
      repositoryUrl: communitySource.repositoryUrl,
      trustExecution: false,
      publisher,
    });
    const row = page.getByRole("listitem", { name: communitySource.repositoryUrl });
    const details = row.getByRole("button", { name: "Details", exact: true });
    await expect(details).toHaveAttribute("aria-expanded", "false");
    const signer = row.getByText(publisher.method === "keyless" ? publisher.identities[0] : publisher.pem);
    await expect(signer).toBeHidden();
    await details.press("Enter");
    await expect(details).toHaveAttribute("aria-expanded", "true");
    await expect(row.getByText("Source publisher")).toBeVisible();
    await expect(signer).toBeVisible();
    if (publisher.method === "keyless") {
      await expect(row.getByText(publisher.issuer, { exact: true })).toBeVisible();
      await expect(row.getByText(publisher.identities[1], { exact: true })).toBeVisible();
    }
    await expect(row.getByText("Disabled since", { exact: false })).toBeVisible();
    await expectNoHorizontalOverflow(page);
    await details.click();
    await expect(signer).toBeHidden();
  });
}

test("source details include metadata even without a publisher", async ({ page }) => {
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
  await expect(row.getByText("Approve each release digest before installing.")).toBeVisible();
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
    if (path === `/api/v1/providers/${encodeURIComponent(providerId)}/history` && route.request().method() === "GET")
      return json(route, currentHistory());
    if (
      path ===
      `/api/v1/provider-sources/${communitySourceId}/providers/${encodeURIComponent(providerId)}/releases/1.0.0`
    ) {
      expect(route.request().method()).toBe("GET");
      expect(source.revokedAt).toBeNull();
      return json(route, inspection({ indexDigest: provider().indexDigest }));
    }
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
  await expect(page.getByRole("switch", { name: "Automatic updates for Fixture provider" })).toBeDisabled();
  await page.getByRole("button", { name: "Releases for Fixture provider" }).click();
  await expect(page.getByRole("region", { name: "Current release" })).toContainText("Source trust revoked");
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
  await expect(page.getByRole("button", { name: "Releases for Fixture provider" })).toBeEnabled();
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

test("source search and trust filters compose while shared refresh preserves drafts across integration tabs", async ({
  page,
}) => {
  const entries: ProviderSource[] = [
    { ...communitySource, availableProviders: [] },
    {
      ...communitySource,
      id: "00000000-0000-4000-8000-000000000002",
      repositoryUrl: "https://registry.example/other/providers",
      revokedAt: timestamp,
      availableProviders: [],
    },
    {
      ...communitySource,
      id: "00000000-0000-4000-8000-000000000003",
      repositoryUrl: "https://registry.example/broken/providers",
      lastError: "Repository unavailable",
      availableProviders: [],
    },
  ];
  let sourceReads = 0;
  let providerReads = 0;
  let releaseRefresh: () => void = () => {};
  const refreshGate = new Promise<void>((resolve) => {
    releaseRefresh = resolve;
  });
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/provider-sources") {
      sourceReads += 1;
      if (sourceReads > 1) await refreshGate;
      return json(route, entries);
    }
    if (path === "/api/v1/providers") {
      providerReads += 1;
      return json(route, [provider()]);
    }
    return fallback(route);
  });
  await page.goto("/integrations/sources");
  const list = page.getByRole("list", { name: "Provider sources", exact: true });
  await expect(list.getByRole("listitem")).toHaveCount(3);
  const search = page.getByRole("textbox", { name: "Search sources", exact: true });
  const status = page.getByRole("combobox", { name: "Source status", exact: true });
  await status.click();
  await page.getByRole("option", { name: "Trust revoked", exact: true }).click();
  await expect(list.getByRole("listitem")).toHaveCount(1);
  await search.fill("broken");
  await expect(page.getByText("No matching sources", { exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Clear filters", exact: true }).click();
  await expect(search).toHaveValue("");
  await expect(status).toHaveText("All sources");
  await expect(list.getByRole("listitem")).toHaveCount(3);
  await status.click();
  await page.getByRole("option", { name: "Needs attention", exact: true }).click();
  await search.fill("broken");
  await expect(list.getByRole("listitem")).toHaveCount(1);
  await expect(list.getByText(entries[2].repositoryUrl, { exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Add source", exact: true }).click();
  await page.getByLabel("OCI repository URL").fill("https://registry.example/unsaved/providers");
  const refresh = page.getByRole("button", { name: "Refresh integrations", exact: true });
  await expect(
    page.getByRole("region", { name: "Source filters" }).getByRole("button", { name: /Refresh/ }),
  ).toHaveCount(0);
  await refresh.click();
  await expect.poll(() => sourceReads).toBe(2);
  await expect(refresh).toBeDisabled();
  releaseRefresh();
  await expect(refresh).toBeEnabled();
  await expect(search).toHaveValue("broken");
  await expect(status).toHaveText("Needs attention");
  await expect(page.getByLabel("OCI repository URL")).toHaveValue("https://registry.example/unsaved/providers");
  await page.getByRole("tab", { name: "Providers", exact: true }).click();
  await expect(page.getByRole("heading", { name: "Fixture provider", exact: true })).toBeVisible();
  const previousReads = providerReads;
  await refresh.click();
  await expect.poll(() => providerReads).toBe(previousReads + 1);
  await expect(page.getByRole("combobox", { name: "Provider status", exact: true })).toBeVisible();
  await expectNoHorizontalOverflow(page);
});

test("each provider source keeps its own check interval and can still refresh manually", async ({ page }) => {
  const other = { ...communitySource, id: exampleSourceId, repositoryUrl: "https://registry.example/other" };
  let source = { ...communitySource };
  let saves = 0;
  let refreshes = 0;
  await mockApi(page, async (route) => {
    const request = route.request();
    const path = new URL(request.url()).pathname;
    if (path === "/api/v1/providers") return json(route, []);
    if (path === "/api/v1/provider-sources") return json(route, [source, other]);
    if (path === `/api/v1/provider-sources/${source.id}/checks`) {
      expect(request.method()).toBe("PUT");
      expect(request.postDataJSON()).toEqual({ enabled: false, intervalMinutes: 45 });
      if (++saves === 1)
        return json(route, { code: "internal", message: "Could not save checks", fieldProblems: [] }, 500);
      source = { ...source, checks: request.postDataJSON() };
      return json(route, source);
    }
    if (path === `/api/v1/provider-sources/${source.id}/refresh`) {
      refreshes++;
      return json(route, source);
    }
    return fallback(route);
  });
  await page.goto("/integrations/sources");
  const row = page.getByRole("listitem", { name: source.repositoryUrl });
  const second = page.getByRole("listitem", { name: other.repositoryUrl });
  await expect(row.getByText("Checks every 6h")).toBeVisible();
  const details = row.getByRole("button", { name: "Details", exact: true });
  await details.click();
  const interval = row.getByRole("spinbutton", { name: "Check interval (minutes)" });
  const toggle = row.getByRole("switch", { name: "Automatic update checks" });
  await expect(toggle).toBeChecked();
  await expect(interval).toHaveValue("360");
  await interval.fill("0");
  await row.getByRole("button", { name: "Save checks" }).click();
  await expect(interval).not.toHaveJSProperty("validationMessage", "");
  await interval.fill("45");
  await toggle.click();
  await row.getByRole("button", { name: "Save checks" }).click();
  await expect(row.getByText("Could not save checks")).toBeVisible();
  await expect(interval).toHaveValue("45");
  await expect(toggle).not.toBeChecked();
  await row.getByRole("button", { name: "Save checks" }).click();
  await expect(row.getByText("Update checks saved.")).toBeVisible();
  await expect(row.getByText("Manual checks")).toBeVisible();
  await expect(second.getByText("Checks every 6h")).toBeVisible();
  await page.reload();
  await details.click();
  await expect(toggle).not.toBeChecked();
  await expect(interval).toHaveValue("45");
  await second.getByRole("button", { name: "Details", exact: true }).click();
  await expect(second.getByRole("switch", { name: "Automatic update checks" })).toBeChecked();
  await expect(second.getByRole("spinbutton")).toHaveValue("360");
  await row.getByRole("button", { name: `Refresh ${source.repositoryUrl}` }).click();
  await expect.poll(() => refreshes).toBe(1);
  await expectNoHorizontalOverflow(page);
});
