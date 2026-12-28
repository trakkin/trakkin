import { authenticationInspection, configurationInspection } from "#tests/e2e/connections/fixtures.ts";
import {
  apiError,
  connection,
  connectionId,
  fallback,
  json,
  mockApi,
  source,
  sourceId,
  refreshScan,
  discoveryId,
  discovery,
} from "#tests/support/api.ts";
import { expect, expectNoHorizontalOverflow, test } from "#tests/support/app.ts";

test("unavailable native sources cannot scan", async ({ page }) => {
  let scanRequests = 0;
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    const method = route.request().method();
    if (path === "/api/v1/connections")
      return json(route, [{ ...connection, sources: [{ ...source, availability: "unavailable" }] }]);
    if (path.endsWith("/inspection")) return json(route, configurationInspection("v1"));
    if (path === `/api/v1/connections/${connectionId}/sources`) {
      return json(route, [{ ...source, availability: "unavailable" }]);
    }
    if (path.endsWith("/scans") && method === "POST") scanRequests += 1;
    return fallback(route);
  });

  await page.goto("/integrations/connections");
  await page.getByRole("button", { name: "Expand Fixture account" }).first().click();
  const scan = page.getByRole("button", { name: "Scan", exact: true });
  await expect(scan).toBeDisabled();
  await scan.dispatchEvent("click");
  expect(scanRequests).toBe(0);
  await expectNoHorizontalOverflow(page);
});

test("explains failed source discovery during connection setup", async ({ page }) => {
  await mockApi(page, async (route) => {
    const url = new URL(route.request().url());
    const method = route.request().method();
    if (url.pathname === "/api/v1/connections" && method === "GET")
      return json(route, [{ ...connection, sources: [] }]);
    if (url.pathname === `/api/v1/connections/${connectionId}/sources` && method === "GET") return json(route, []);
    if (url.pathname === `/api/v1/connections/${connectionId}/inspection` && method === "GET") {
      return json(route, authenticationInspection());
    }
    if (url.pathname === `/api/v1/connections/${connectionId}/discovery` && method === "POST") {
      return json(
        route,
        {
          ...discovery("failed", true),
          kind: "sourceDiscovery",
          sourceId: null,
          error: "Sources could not be discovered. Check the connection and try again.",
        },
        202,
      );
    }
    return fallback(route);
  });

  await page.goto("/integrations/connections");
  await page.getByRole("button", { name: "Expand Fixture account" }).first().click();
  await page.getByRole("tab", { name: /^Libraries/ }).click();
  await page.getByRole("button", { name: "Discover", exact: true }).click();
  await expect(page.getByRole("alert")).toContainText(
    "Sources could not be discovered. Check the connection and try again.",
  );
  await expect(page.getByRole("alert")).not.toContainText("connection_discovery_failed");
});

test("scan pending state stays local and survives collapse until the discovery finishes", async ({ page }) => {
  let scans = 0;
  let releaseScan: () => void = () => {};
  const gate = new Promise<void>((resolve) => {
    releaseScan = resolve;
  });
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/connections") return json(route, [{ ...connection, sources: [source] }]);
    if (path === `/api/v1/connections/${connectionId}/sources`) return json(route, [source]);
    if (path === `/api/v1/connections/${connectionId}/inspection`) return json(route, configurationInspection("v1"));
    if (path === `/api/v1/sources/${sourceId}/scans`) {
      scans += 1;
      await gate;
      return json(route, refreshScan(), 202);
    }
    return fallback(route);
  });
  await page.goto("/integrations/connections");
  await page.getByRole("button", { name: "Expand Fixture account" }).first().click();
  const scan = page.getByRole("button", { name: "Scan", exact: true });
  await scan.click();
  await expect.poll(() => scans).toBe(1);
  await expect(scan).toBeDisabled();
  await page.getByRole("button", { name: "Collapse Fixture account" }).first().click();
  await page.getByRole("button", { name: "Expand Fixture account" }).first().click();
  await expect(scan).toBeDisabled();
  expect(scans).toBe(1);
  releaseScan();
  await expect(scan).toBeEnabled();
  await scan.click();
  await expect.poll(() => scans).toBe(2);
  await expect(scan).toBeEnabled();
  await expectNoHorizontalOverflow(page);
});

for (const failed of [false, true]) {
  test(`source refresh waits for its run and reports ${failed ? "failure" : "completion"}`, async ({ page }) => {
    let releaseRun: () => void = () => {};
    const gate = new Promise<void>((resolve) => {
      releaseRun = resolve;
    });
    let polled = false;
    await mockApi(page, async (route) => {
      const path = new URL(route.request().url()).pathname;
      if (path === "/api/v1/connections") return json(route, [{ ...connection, sources: [source] }]);
      if (path === `/api/v1/connections/${connectionId}/sources`) return json(route, [source]);
      if (path.endsWith("/inspection")) return json(route, configurationInspection("v1"));
      if (path === `/api/v1/sources/${sourceId}/scans`) return json(route, refreshScan("queued"), 202);
      if (path === `/api/v1/sources/${sourceId}/scans/latest`) {
        polled = true;
        await gate;
        return json(route, refreshScan(failed ? "failed" : "complete"));
      }
      return fallback(route);
    });
    await page.goto("/integrations/connections");
    await page.getByRole("button", { name: "Expand Fixture account" }).first().click();
    const scan = page.getByRole("button", { name: "Scan", exact: true });
    await scan.click();
    await expect.poll(() => polled).toBe(true);
    await expect(scan).toBeDisabled();
    releaseRun();
    await expect(scan).toBeEnabled();
    if (failed) await expect(page.getByRole("alert")).toContainText("The source scan failed");
    else await expect(page.getByRole("alert")).toHaveCount(0);
  });
}

test("native scopes track scan busy state independently", async ({ page }) => {
  const secondId = "44444444-4444-4444-4444-444444444445";
  const secondSource = { ...source, id: secondId, displayName: "Second Catalog" };
  let firstScanRequested = false;
  let scanRequests = 0;
  let releaseFirstScan: () => void = () => {};
  const firstScanGate = new Promise<void>((resolve) => {
    releaseFirstScan = resolve;
  });
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    const method = route.request().method();
    if (path === "/api/v1/connections") return json(route, [{ ...connection, sources: [source, secondSource] }]);
    if (path.endsWith("/inspection")) return json(route, configurationInspection("v1"));
    if (path === `/api/v1/connections/${connectionId}/sources`) return json(route, [source, secondSource]);
    if (method === "POST" && path.endsWith("/scans")) {
      scanRequests += 1;
      if (path === `/api/v1/sources/${sourceId}/scans`) {
        firstScanRequested = true;
        await firstScanGate;
      }
      return json(route, { ...refreshScan(), sourceId: path.split("/")[4] }, 202);
    }
    return fallback(route);
  });
  await page.goto("/integrations/connections");
  await page.getByRole("button", { name: "Expand Fixture account" }).first().click();
  const first = page.getByRole("button", { name: "Scan", exact: true }).nth(0);
  const second = page.getByRole("button", { name: "Scan", exact: true }).nth(1);
  await first.click();
  await expect.poll(() => firstScanRequested).toBe(true);
  await expect(first).toBeDisabled();
  await expect(second).toBeEnabled();
  await second.click();
  await expect.poll(() => scanRequests).toBe(2);
  await expect(second).toBeEnabled();
  releaseFirstScan();
  await expect(first).toBeEnabled();
});

test("selects only chosen sources, scans them, and retains choices through rediscovery", async ({ page }) => {
  const movieId = "33333333-3333-3333-3333-444444444444";
  const televisionId = "33333333-3333-3333-3333-555555555555";
  let sources = [
    { ...source, displayName: "Anime", included: false },
    { ...source, id: movieId, displayName: "Movies", included: false },
  ];
  const scanned: string[] = [];
  const selections: string[][] = [];
  let failSave = false;
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    const method = route.request().method();
    if (path === "/api/v1/connections") return json(route, [{ ...connection, sources }]);
    if (path.endsWith("/inspection"))
      return json(route, {
        fields: [],
        settings: [],
        configuredSecretKeys: [],
        fieldProblems: [],
        authenticationMethods: [],
      });
    if (path === `/api/v1/connections/${connectionId}/sources`) {
      if (method === "PUT") {
        if (failSave) return apiError(route, 503, "selection_failed", "Source selection could not be saved");
        const ids = route.request().postDataJSON().sourceIds as string[];
        if (route.request().postDataJSON().scan) scanned.push(...ids);
        selections.push(ids);
        sources = sources.map((entry) => ({ ...entry, included: ids.includes(entry.id) }));
      }
      return json(route, sources);
    }
    if (path.endsWith("/scans/latest")) return json(route, refreshScan());
    if (path.endsWith("/discovery") && route.request().method() === "POST") {
      sources = [...sources, { ...source, id: televisionId, displayName: "Television", included: false }];
      return json(route, { ...discovery("succeeded", true), kind: "sourceDiscovery" }, 202);
    }
    return fallback(route);
  });
  await page.goto("/integrations/connections");
  await page.getByRole("button", { name: "Expand Fixture account" }).first().click();
  const section = page.getByRole("region", { name: "Connection sources" });
  const anime = section.getByRole("checkbox", { name: "Include Anime (Alex)", exact: true });
  await expect(anime).not.toBeChecked();
  await expect(section.getByRole("button", { name: "Scan", exact: true }).first()).toBeDisabled();
  expect(scanned).toEqual([]);
  await anime.focus();
  await page.keyboard.press("Space");
  await expect(anime).toBeChecked();
  await section.getByRole("button", { name: "Save and scan" }).click();
  await expect.poll(() => scanned).toEqual([sourceId]);
  await expect(section.getByRole("button", { name: "Save and scan" })).toBeEnabled();
  expect(selections).toEqual([[sourceId]]);
  await expect(section.getByRole("checkbox", { name: "Include Movies (Alex)", exact: true })).not.toBeChecked();
  await section.getByRole("button", { name: "Discover", exact: true }).click();
  await expect(section.getByRole("checkbox", { name: "Include Television (Alex)", exact: true })).not.toBeChecked();
  await expect(anime).toBeChecked();
  await page.reload();
  await page.getByRole("button", { name: "Expand Fixture account" }).first().click();
  await expect(anime).toBeChecked();
  await section.getByRole("checkbox", { name: "Select all", exact: true }).click();
  await expect(section.getByRole("checkbox", { name: "Select all", exact: true })).toBeChecked();
  const refreshed = page.waitForResponse((response) => new URL(response.url()).pathname === "/api/v1/connections");
  await page.getByRole("button", { name: "Refresh integrations", exact: true }).click();
  await refreshed;
  await expect(section.getByRole("checkbox", { name: "Select all", exact: true })).toBeChecked();
  failSave = true;
  await section.getByRole("button", { name: "Save", exact: true }).click();
  await expect(section.getByRole("alert")).toHaveText("Source selection could not be saved");
  await expect(section.getByRole("button", { name: "Save", exact: true })).toBeEnabled();
  failSave = false;
  await section.getByRole("button", { name: "Save", exact: true }).click();
  await expect(section.getByRole("button", { name: "Save", exact: true })).toBeDisabled();
  expect(selections.at(-1)).toEqual([sourceId, movieId, televisionId]);
  expect(scanned).toEqual([sourceId]);
  await expectNoHorizontalOverflow(page);
});

test("confirms synchronization impact before excluding a source", async ({ page }) => {
  let included = true;
  let saves = 0;
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/connections") return json(route, [{ ...connection, sources: [{ ...source, included }] }]);
    if (path.endsWith("/inspection"))
      return json(route, {
        fields: [],
        settings: [],
        configuredSecretKeys: [],
        fieldProblems: [],
        authenticationMethods: [],
      });
    if (path === `/api/v1/connections/${connectionId}/sources` && route.request().method() === "PUT") {
      const { sourceIds, confirmSynchronizationImpact } = route.request().postDataJSON();
      expect(sourceIds).toEqual([]);
      if (!confirmSynchronizationImpact) {
        return apiError(route, 409, "source_selection_confirmation_required", "Affected policies: Anime progress.");
      }
      saves += 1;
      included = false;
      return json(route, [{ ...source, included }]);
    }
    return fallback(route);
  });
  await page.goto("/integrations/connections");
  await page.getByRole("button", { name: "Expand Fixture account" }).first().click();
  const section = page.getByRole("region", { name: "Connection sources" });
  await section.getByRole("checkbox", { name: "Include Fixture Catalog (Alex)", exact: true }).click();
  const save = section.getByRole("button", { name: "Save", exact: true });
  await save.click();
  const dialog = page.getByRole("alertdialog");
  await expect(dialog).toContainText("disable the policies listed below and stop their current runs");
  await expect(dialog).toContainText("Anime progress");
  expect(saves).toBe(0);
  await dialog.getByRole("button", { name: "Cancel" }).click();
  await expect(save).toBeFocused();
  expect(included).toBe(true);
  await save.click();
  await dialog.getByRole("button", { name: "Save selection" }).click();
  await expect(dialog).toBeHidden();
  await expect(
    section.getByRole("checkbox", { name: "Include Fixture Catalog (Alex)", exact: true }),
  ).not.toBeChecked();
  await expect(section.getByRole("button", { name: "Save", exact: true })).toBeDisabled();
  expect(saves).toBe(1);
});

test("save and scan reports the refresh failure reason for its source", async ({ page }) => {
  let refreshes = 0;
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/connections") return json(route, [{ ...connection, sources: [source] }]);
    if (path.endsWith("/inspection")) return json(route, configurationInspection("v1"));
    if (path === `/api/v1/connections/${connectionId}/sources`) return json(route, [source]);
    if (path === `/api/v1/sources/${sourceId}/scans/latest`) {
      refreshes += 1;
      return json(route, { ...refreshScan("failed"), error: "Tracker rate limit requires waiting 60 seconds" }, 202);
    }
    return fallback(route);
  });
  await page.goto("/integrations/connections");
  await page.getByRole("button", { name: "Expand Fixture account" }).first().click();
  const sources = page.getByRole("region", { name: "Connection sources" });
  await sources.getByRole("button", { name: "Save and scan", exact: true }).click();
  await expect(sources.getByRole("alert")).toContainText(
    "Fixture Catalog: Tracker rate limit requires waiting 60 seconds",
  );
  expect(refreshes).toBe(1);
});

test("resumes active discovery beside its connection and cancels that task directly", async ({ page }) => {
  let cancelled = false;
  let starts = 0;
  let awaitingCancellation = false;
  let releasePolling = () => {};
  const cancellation = new Promise<void>((resolve) => {
    releasePolling = resolve;
  });
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    const method = route.request().method();
    if (path === "/api/v1/connections") return json(route, [{ ...connection, sources: [] }]);
    if (path.endsWith("/inspection")) return json(route, authenticationInspection());
    if (path.endsWith("/sources")) return json(route, [source]);
    if (path === `/api/v1/connections/${connectionId}/discovery`) {
      if (method === "POST") starts += 1;
      else if (awaitingCancellation && !cancelled) await cancellation;
      return json(route, discovery(cancelled ? "cancelled" : "running", cancelled));
    }
    if (path.endsWith(`/discovery/${discoveryId}/cancellation`)) {
      cancelled = true;
      releasePolling();
      return json(route, discovery("cancelled", true));
    }
    return fallback(route);
  });
  await page.goto("/integrations/connections");
  await page.getByRole("button", { name: "Expand Fixture account" }).first().click();
  await page.getByRole("tab", { name: /^Libraries/ }).click();
  const sources = page.getByRole("region", { name: "Connection sources" });
  await expect(sources.getByRole("status")).toHaveText("Discovering sources");
  awaitingCancellation = true;
  await sources.getByRole("button", { name: "Cancel", exact: true }).click();
  await expect(page.getByRole("alert")).toContainText("Source discovery was cancelled.");
  await expect(sources.getByRole("button", { name: "Discover", exact: true })).toBeEnabled();
  expect(cancelled).toBe(true);
  expect(starts).toBe(0);
});

for (const callbacks of [false, true]) {
  test(`connection callbacks are ${callbacks ? "visible directly when supported" : "hidden when unsupported"}`, async ({
    page,
  }) => {
    const callbackPath = "/callbacks/v1/12e6fdce-af39-4d41-ac43-0392681ade0c";
    let endpointReads = 0;
    await mockApi(page, async (route) => {
      const path = new URL(route.request().url()).pathname;
      if (path === "/api/v1/connections") return json(route, [{ ...connection, sources: [source] }]);
      if (path === `/api/v1/connections/${connectionId}/callback-endpoint`) {
        endpointReads += 1;
        return json(route, { path: callbackPath });
      }
      if (path === `/api/v1/connections/${connectionId}/sources`) return json(route, [source]);
      if (path === `/api/v1/connections/${connectionId}/inspection`)
        return json(route, {
          fields: [],
          settings: [],
          configuredSecretKeys: [],
          fieldProblems: [],
          authenticationMethods: [],
        });
      if (path === `/api/v1/sources/${sourceId}/profile`) return json(route, { callbacks });
      return fallback(route);
    });
    await page.goto("/integrations/connections");
    await page.getByRole("button", { name: "Expand Fixture account" }).first().click();
    await page.getByRole("tab", { name: "Settings & account", exact: true }).click();
    if (callbacks) {
      const section = page.getByRole("region", { name: "Provider callbacks", exact: true });
      await expect(section.getByRole("textbox", { name: "Provider callback URL" })).toHaveValue(
        new URL(callbackPath, page.url()).href,
      );
      await expect(section.getByRole("button", { name: "Copy callback URL" })).toBeVisible();
      await expect(section.locator("summary")).toHaveCount(0);
      expect(endpointReads).toBeGreaterThan(0);
    } else {
      await expect(page.getByRole("textbox", { name: "Provider callback URL" })).toHaveCount(0);
      expect(endpointReads).toBe(0);
    }
  });
}

test("find a connection by library name and open its saved catalog", async ({ page }) => {
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/connections")
      return json(route, [{ ...connection, sources: [{ ...source, displayName: "Weekend films" }] }]);
    if (path.endsWith("/inspection")) return json(route, configurationInspection("v1"));
    return fallback(route);
  });
  await page.goto("/integrations/connections");
  await page.getByLabel("Search connections").fill("weekend");
  await page.getByRole("button", { name: "Expand Fixture account" }).first().click();
  await expect(page.getByRole("link", { name: "Open Weekend films in catalog" })).toHaveAttribute(
    "href",
    `/catalog?connection=${connectionId}&source=${sourceId}`,
  );
  await expectNoHorizontalOverflow(page);
});
