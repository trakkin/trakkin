import type { ProviderSourceResponse as ProviderSource } from "#/lib/api/generated/client.ts";
import { apiError, mockApi } from "#tests/support/api.ts";
import { expect, test } from "#tests/support/app.ts";
import { provider, providerRelease, providerSource, providerSourceId, timestamp } from "#tests/support/providers.ts";

const { repositoryUrl } = providerSource();
const trustLabel = "I trust this source and allow Trakkin to run its providers.";

test("execution trust covers only the repository and publisher that were reviewed", async ({ page }) => {
  await mockApi(page);
  await page.goto("/integrations/sources?add=1");
  const repository = page.getByLabel("OCI repository URL");
  const method = page.getByRole("combobox", { name: "Verification method" });
  const identity = page.getByLabel("Certificate identities");
  const confirm = page.getByLabel(trustLabel);
  const submit = page.getByRole("button", { name: "Trust source", exact: true });
  await repository.fill(repositoryUrl);
  await expect(submit).toBeDisabled();
  await method.click();
  await page.getByRole("option", { name: "Sigstore identity" }).click();
  await page.getByLabel("OIDC issuer").fill("https://issuer.example");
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

test("a source can be added for browsing with a Sigstore identity or a public key", async ({ page }) => {
  const identities = ["build", "next"].map(
    (name) => `https://github.com/example/books/.github/workflows/${name}.yaml@refs/heads/main`,
  );
  const issuer = "https://token.actions.githubusercontent.com";
  const pem = "-----BEGIN PUBLIC KEY-----\nfixture\n-----END PUBLIC KEY-----";
  const added: { publisher: unknown }[] = [];
  const sources: ProviderSource[] = [];
  await mockApi(page, {
    "GET /providers": [],
    "GET /provider-sources": () => sources,
    "POST /provider-sources": ({ body }) => {
      added.push(body);
      const source = providerSource({ ...body, id: `source-${added.length}`, revokedAt: timestamp });
      sources.push(source);
      return source;
    },
  });
  await page.goto("/integrations/sources?add=1");
  const browse = page.getByRole("button", { name: "Browse only" });
  const problem = page.getByRole("alert");
  const choose = async (repository: string, method: string) => {
    await page.getByLabel("OCI repository URL").fill(repository);
    await page.getByRole("combobox", { name: "Verification method" }).click();
    await page.getByRole("option", { name: method }).click();
  };
  await choose(repositoryUrl, "Sigstore identity");
  await page.getByLabel("OIDC issuer").fill(issuer);
  await browse.click();
  await expect(problem).toContainText("at least one certificate identity");
  await page.getByLabel("Certificate identities").fill([identities[0], identities[0]].join("\n"));
  await browse.click();
  await expect(problem).toContainText("distinct certificate identities");
  await page.getByLabel("Certificate identities").fill(identities.join("\n"));
  const interval = page.getByRole("spinbutton", { name: "Check interval (minutes)" });
  await interval.fill("0");
  await browse.click();
  await expect(interval).not.toHaveJSProperty("validationMessage", "");
  expect(added).toEqual([]);
  await interval.fill("90");
  await browse.click();
  const row = page.getByRole("listitem", { name: repositoryUrl });
  await row.getByRole("button", { name: "Details", exact: true }).click();
  await expect(row.getByText(identities[1], { exact: true })).toBeVisible();

  await page.getByRole("button", { name: "Add source", exact: true }).first().click();
  await choose("https://registry.example/other", "Public key (PEM)");
  await page.getByLabel("Publisher public key (PEM)").fill(pem);
  await browse.click();
  await expect(page.getByRole("list", { name: "Provider sources" }).getByRole("listitem")).toHaveCount(2);
  expect(added).toEqual([
    {
      repositoryUrl,
      trustExecution: false,
      checks: { enabled: true, intervalMinutes: 90 },
      publisher: { method: "keyless", issuer, identities },
    },
    expect.objectContaining({ trustExecution: false, publisher: { method: "publicKey", pem } }),
  ]);
});

test("a source's trust can be revoked and restored without removing its providers", async ({ page }) => {
  let source = providerSource();
  let attempts = 0;
  await mockApi(page, {
    "GET /provider-sources": () => [source],
    "GET /provider-sources/*/providers/*/releases/*": providerRelease(),
    "GET /providers/*/history": [],
    "PUT /provider-sources/*/trust": ({ body }) => {
      if (++attempts === 1) return apiError(500, "internal", "Trust change failed");
      source = providerSource({ revokedAt: body.trusted ? null : timestamp });
      return source;
    },
  });
  await page.goto("/integrations/sources");
  const trust = page.getByRole("switch", { name: `Allow providers from ${repositoryUrl} to run` });
  const connect = page.getByRole("button", { name: "Connect Fixture provider" });
  await trust.press("Space");
  await expect(page.getByRole("alert").filter({ hasText: "Trust change failed" })).toBeVisible();
  await expect(trust).toBeChecked();
  await trust.press("Space");
  await expect(trust).not.toBeChecked();
  await expect(page.getByText("Trust revoked", { exact: true })).toBeVisible();
  await page.getByRole("tab", { name: "Providers", exact: true }).click();
  await expect(connect).toBeDisabled();
  await expect(page.getByRole("switch", { name: "Automatic updates for Fixture provider" })).toBeDisabled();
  await page.getByRole("button", { name: "Releases for Fixture provider" }).click();
  await expect(page.getByRole("region", { name: "Current release" })).toContainText("Source trust revoked");
  await page.getByRole("tab", { name: /^Sources/ }).click();
  await trust.click();
  await expect(trust).toBeChecked();
  await page.getByRole("tab", { name: "Providers", exact: true }).click();
  await expect(connect).toBeEnabled();
});

test("source filters compose and survive a refresh together with an unsaved source", async ({ page }) => {
  const refreshed = Promise.withResolvers<void>();
  let reads = 0;
  await mockApi(page, {
    "GET /provider-sources": async () => {
      if (++reads > 1) await refreshed.promise;
      return [
        providerSource(),
        providerSource({
          id: "revoked",
          repositoryUrl: "https://registry.example/other/providers",
          revokedAt: timestamp,
        }),
        providerSource({
          id: "broken",
          repositoryUrl: "https://registry.example/broken/providers",
          lastError: "Repository unavailable",
        }),
      ];
    },
    "GET /providers": [provider()],
  });
  await page.goto("/integrations/sources");
  const rows = page.getByRole("list", { name: "Provider sources", exact: true }).getByRole("listitem");
  const search = page.getByRole("textbox", { name: "Search sources", exact: true });
  const status = page.getByRole("combobox", { name: "Source status", exact: true });
  await status.click();
  await page.getByRole("option", { name: "Trust revoked", exact: true }).click();
  await expect(rows).toHaveCount(1);
  await search.fill("broken");
  await page.getByRole("button", { name: "Clear filters", exact: true }).click();
  await expect(rows).toHaveCount(3);
  await status.click();
  await page.getByRole("option", { name: "Needs attention", exact: true }).click();
  await search.fill("broken");
  await expect(rows).toHaveCount(1);
  await expect(rows).toContainText("Repository unavailable");
  await page.getByRole("button", { name: "Add source", exact: true }).click();
  await page.getByLabel("OCI repository URL").fill("https://registry.example/unsaved/providers");
  const refresh = page.getByRole("button", { name: "Refresh integrations", exact: true });
  await refresh.click();
  await expect(refresh).toBeDisabled();
  refreshed.resolve();
  await expect(refresh).toBeEnabled();
  await expect(search).toHaveValue("broken");
  await expect(status).toHaveText("Needs attention");
  await expect(page.getByLabel("OCI repository URL")).toHaveValue("https://registry.example/unsaved/providers");
});

test("each source keeps its own check interval and can still be refreshed by hand", async ({ page }) => {
  const other = providerSource({ id: "other", repositoryUrl: "https://registry.example/other" });
  const refreshes: string[][] = [];
  let source = providerSource();
  let saves = 0;
  await mockApi(page, {
    "GET /provider-sources": () => [source, other],
    "PUT /provider-sources/*/checks": ({ body }) => {
      expect(body).toEqual({ enabled: false, intervalMinutes: 45 });
      if (++saves === 1) return apiError(500, "internal", "Could not save checks");
      source = providerSource({ checks: body });
      return source;
    },
    "POST /provider-sources/*/refresh": ({ params }) => {
      refreshes.push(params);
      return source;
    },
  });
  await page.goto("/integrations/sources");
  const row = page.getByRole("listitem", { name: repositoryUrl });
  await row.getByRole("button", { name: "Details", exact: true }).click();
  const interval = row.getByRole("spinbutton", { name: "Check interval (minutes)" });
  const automatic = row.getByRole("switch", { name: "Automatic update checks" });
  const save = row.getByRole("button", { name: "Save checks" });
  await interval.fill("0");
  await save.click();
  await expect(interval).not.toHaveJSProperty("validationMessage", "");
  await interval.fill("45");
  await automatic.click();
  await save.click();
  await expect(row.getByText("Could not save checks")).toBeVisible();
  await expect(interval).toHaveValue("45");
  await expect(automatic).not.toBeChecked();
  await save.click();
  await expect(row.getByText("Manual checks")).toBeVisible();
  await expect(page.getByRole("listitem", { name: other.repositoryUrl }).getByText("Checks every 6h")).toBeVisible();
  await row.getByRole("button", { name: `Refresh ${repositoryUrl}` }).click();
  await expect.poll(() => refreshes).toEqual([[providerSourceId]]);
});
