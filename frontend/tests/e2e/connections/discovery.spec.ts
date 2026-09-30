import { configurationInspection } from "$tests/e2e/connections/fixtures";
import {
  connection,
  connectionId,
  fallback,
  json,
  mockApi,
  source,
  sourceId,
  refreshScan,
  discovery,
} from "$tests/support/api";
import { expect, expectNoHorizontalOverflow, test } from "$tests/support/app";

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
      return json(route, configurationInspection("v1"));
    }
    if (url.pathname === `/api/v1/connections/${connectionId}/discovery` && method === "POST") {
      return json(
        route,
        {
          ...discovery("failed", true),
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

test("discovery lists new sources beside the known ones", async ({ page }) => {
  let sources = [{ ...source, displayName: "Anime" }];
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/connections") return json(route, [{ ...connection, sources }]);
    if (path.endsWith("/inspection")) return json(route, configurationInspection("v1"));
    if (path === `/api/v1/connections/${connectionId}/sources`) return json(route, sources);
    if (path.endsWith("/discovery") && route.request().method() === "POST") {
      sources = [...sources, { ...source, id: "33333333-3333-3333-3333-555555555555", displayName: "Television" }];
      return json(route, discovery("succeeded", true), 202);
    }
    return fallback(route);
  });
  await page.goto("/integrations/connections");
  await page.getByRole("button", { name: "Expand Fixture account" }).first().click();
  const section = page.getByRole("region", { name: "Connection sources" });
  await expect(section.getByText("Television", { exact: true })).toHaveCount(0);
  await section.getByRole("button", { name: "Discover", exact: true }).click();
  await expect(section.getByText("Television", { exact: true })).toBeVisible();
  await expect(section.getByRole("button", { name: "Scan", exact: true })).toHaveCount(2);
  await expectNoHorizontalOverflow(page);
});
