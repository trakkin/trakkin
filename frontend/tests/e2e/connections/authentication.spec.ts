import {
  adapterField,
  deletionImpact,
  authenticationInspection,
  configuredAuthenticationInspection,
  configurationInspection,
  inputRequiredAuthentication,
  waitingAuthentication,
  completedAuthentication,
} from "#tests/e2e/connections/fixtures.ts";
import {
  apiError,
  authenticationId,
  connection,
  connectionId,
  fallback,
  json,
  mockApi,
  source,
  discovery,
} from "#tests/support/api.ts";
import { expect, expectNoHorizontalOverflow, test } from "#tests/support/app.ts";

test("completed authentication can reconnect after saving configuration", async ({ page }) => {
  let configurationRequests = 0;
  let authenticationRequests = 0;
  let continuationRequests = 0;
  let revision = "v1";
  const commands: string[] = [];
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/connections") return json(route, [{ ...connection, sources: [] }]);
    if (path.endsWith("/inspection")) {
      return json(route, {
        ...configurationInspection(revision),
        authenticationMethods: authenticationInspection().authenticationMethods,
      });
    }
    if (path.endsWith("/sources")) return json(route, []);
    if (path.endsWith("/configuration")) {
      configurationRequests += 1;
      commands.push("configure");
      if (configurationRequests === 2) {
        return apiError(route, 503, "configuration_failed", "Configuration could not be saved");
      }
      revision = route.request().postDataJSON().settings[0].value.value;
      return json(route, connection);
    }
    if (path.endsWith("/authentications")) {
      authenticationRequests += 1;
      commands.push("authenticate");
      return json(route, inputRequiredAuthentication(), 201);
    }
    if (path.endsWith("/continuation")) {
      continuationRequests += 1;
      return json(route, completedAuthentication());
    }
    if (path.endsWith("/discovery") && route.request().method() === "POST") {
      return json(route, { ...discovery("succeeded", true), kind: "source_discovery", sourceId: null }, 202);
    }
    return fallback(route);
  });

  await page.goto("/integrations/connections");
  await page.getByRole("button", { name: "Expand Fixture account" }).first().click();
  await page.getByLabel("Account name").fill("Alex");
  await page.getByRole("button", { name: "Connect", exact: true }).click();
  await page.getByLabel("Verification code").fill("123456");
  await page.getByRole("button", { name: "Continue", exact: true }).click();
  await expect(page.getByText("Connected as Alex")).toBeVisible();
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect(page.getByRole("alert")).toContainText("Configuration could not be saved");
  await expect(page.getByText("Connected as Alex")).toBeVisible();
  await page.getByLabel("Catalog revision").click();
  await page.getByRole("option", { name: "Revision v2", exact: true }).click();
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect(page.getByText("Connected as Alex")).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Connect", exact: true })).toBeEnabled();
  await expect(page.getByLabel("Catalog revision")).toHaveText("Revision v2");
  await page.getByLabel("Account name").fill("Alex");
  await page.getByRole("button", { name: "Connect", exact: true }).click();
  await expect(page.getByLabel("Verification code")).toBeVisible();
  expect(authenticationRequests).toBe(2);
  expect(commands).toEqual(["configure", "authenticate", "configure", "configure", "configure", "authenticate"]);
  expect(continuationRequests).toBe(1);
  await page.getByLabel("Verification code").fill("654321");
  await page.getByRole("button", { name: "Continue", exact: true }).click();
  await expect(page.getByText("Connected as Alex")).toBeVisible();
  expect(continuationRequests).toBe(2);
  await expectNoHorizontalOverflow(page);
});

test("authenticates and discovers native scopes", async ({ page }) => {
  let discovered = false;
  let inspectionFailed = false;
  let connectionDisplayName = connection.displayName;
  const connectionMockModes = new Set<"deferRefresh">();
  let staleConnectionRefreshRequested = false;
  let releaseStaleConnectionRefresh: () => void = () => {};
  const staleConnectionRefreshGate = new Promise<void>((resolve) => {
    releaseStaleConnectionRefresh = resolve;
  });
  await mockApi(page, async (route) => {
    const url = new URL(route.request().url());
    const method = route.request().method();
    if (url.pathname === "/api/v1/connections" && method === "GET") {
      const snapshot = { ...connection, displayName: connectionDisplayName, sources: discovered ? [source] : [] };
      if (connectionMockModes.delete("deferRefresh")) {
        staleConnectionRefreshRequested = true;
        await staleConnectionRefreshGate;
      }
      return json(route, [snapshot]);
    }
    if (url.pathname === `/api/v1/connections/${connectionId}` && method === "PATCH") {
      connectionDisplayName = ((await route.request().postDataJSON()) as { displayName: string }).displayName;
      return json(route, { ...connection, displayName: connectionDisplayName });
    }
    if (url.pathname === `/api/v1/connections/${connectionId}/inspection`) {
      if (discovered && !inspectionFailed) {
        inspectionFailed = true;
        return apiError(route, 503, "provider_unavailable", "The provider did not respond in time. Try again.");
      }
      return json(route, authenticationInspection());
    }
    if (url.pathname === `/api/v1/connections/${connectionId}/sources` && method === "GET") {
      return json(route, discovered ? [source] : []);
    }
    if (url.pathname === `/api/v1/connections/${connectionId}/authentications` && method === "POST") {
      return json(route, inputRequiredAuthentication(), 201);
    }
    if (
      url.pathname === `/api/v1/connections/${connectionId}/authentications/${authenticationId}/continuation` &&
      method === "POST"
    ) {
      return json(route, completedAuthentication());
    }
    if (url.pathname === `/api/v1/connections/${connectionId}/discovery` && method === "POST") {
      discovered = true;
      return json(route, { ...discovery("succeeded", true), kind: "source_discovery", sourceId: null }, 202);
    }
    return fallback(route);
  });

  await page.goto("/integrations/connections");
  await page.getByRole("button", { name: "Expand Fixture account" }).first().click();
  await page.getByRole("button", { name: "Connect", exact: true }).click();
  await expect(page.getByLabel("Account name")).toHaveAttribute("aria-invalid", "true");
  await expect(page.getByRole("alert")).toHaveCount(0);
  await page.getByLabel("Account name").fill("Alex");
  await expect(page.getByLabel("Account name")).toHaveAttribute("aria-invalid", "false");
  await page.getByRole("button", { name: "Connect", exact: true }).click();
  await page.getByLabel("Verification code").fill("123456");
  await page.getByRole("button", { name: "Continue" }).click();
  await expect(page.getByText("Connected as Alex")).toBeVisible();
  await expect(page.getByText("The provider did not respond in time. Try again.")).toBeVisible();
  await page.getByRole("tab", { name: /^Libraries/ }).click();
  await expect(page.getByText("Fixture Catalog")).toBeVisible();
  await expect(page.getByRole("button", { name: "Scan", exact: true })).toBeEnabled();
  await expect(page.getByRole("alert")).toHaveCount(0);
  await page.getByRole("tab", { name: "Settings & account" }).click();
  const retry = page.getByRole("alert").getByRole("button", { name: "Retry settings" });
  await retry.click();
  await expect(retry).toBeHidden();
  await expect(page.getByText("Connected as Alex")).toBeVisible();

  connectionMockModes.add("deferRefresh");
  await page.getByRole("button", { name: "Refresh integrations", exact: true }).click();
  await expect.poll(() => staleConnectionRefreshRequested).toBe(true);
  await page.getByRole("button", { name: "Actions for Fixture account" }).click();
  await page.getByRole("menuitem", { name: "Rename" }).click();
  const rename = page.getByRole("dialog", { name: "Rename connection" });
  await rename.getByLabel("Name").fill("Renamed fixture account");
  await rename.getByRole("button", { name: "Save connection name" }).click();
  await expect(page.getByText("Renamed fixture account", { exact: true })).toBeVisible();
  const staleConnectionResponse = page.waitForResponse(
    (response) => new URL(response.url()).pathname === "/api/v1/connections" && response.request().method() === "GET",
  );
  releaseStaleConnectionRefresh();
  await staleConnectionResponse;
  await page.evaluate(
    () => new Promise<void>((resolve) => requestAnimationFrame(() => requestAnimationFrame(() => resolve()))),
  );
  await expect(page.getByText("Renamed fixture account", { exact: true })).toBeVisible();
  await expectNoHorizontalOverflow(page);
});

test("connection authentication polling stops after navigation", async ({ page }) => {
  let continuationRequests = 0;
  let releaseContinuation: () => void = () => {};
  const continuationGate = new Promise<void>((resolve) => {
    releaseContinuation = resolve;
  });
  await mockApi(page, async (route) => {
    const url = new URL(route.request().url());
    const method = route.request().method();
    if (url.pathname === "/api/v1/connections" && method === "GET")
      return json(route, [{ ...connection, sources: [] }]);
    if (url.pathname === `/api/v1/connections/${connectionId}/inspection`) {
      return json(route, authenticationInspection());
    }
    if (url.pathname === `/api/v1/connections/${connectionId}/sources`) return json(route, []);
    if (url.pathname === `/api/v1/connections/${connectionId}/authentications` && method === "POST") {
      return json(route, waitingAuthentication(), 201);
    }
    if (
      url.pathname === `/api/v1/connections/${connectionId}/authentications/${authenticationId}/continuation` &&
      method === "POST"
    ) {
      continuationRequests += 1;
      await continuationGate;
      return json(route, waitingAuthentication());
    }
    return fallback(route);
  });

  await page.goto("/integrations/connections");
  await page.getByRole("button", { name: "Expand Fixture account" }).first().click();
  await page.getByLabel("Account name").fill("Alex");
  await page.getByRole("button", { name: "Connect", exact: true }).click();
  await expect.poll(() => continuationRequests).toBe(1);
  await page.getByRole("tab", { name: "Providers", exact: true }).click();
  await expect(page).toHaveURL(/\/integrations\/providers$/);
  releaseContinuation();
  await page.evaluate(() => new Promise<void>((resolve) => window.setTimeout(resolve, 350)));
  expect(continuationRequests).toBe(1);
  await expectNoHorizontalOverflow(page);
});

test("connection authentication highlights and saves required configuration before connecting", async ({ page }) => {
  let savedConfiguration: unknown;
  let authenticationRequests = 0;
  let authenticationStartedAfterSave = false;
  await mockApi(page, async (route) => {
    const url = new URL(route.request().url());
    const method = route.request().method();
    if (url.pathname === "/api/v1/connections" && method === "GET")
      return json(route, [{ ...connection, sources: [] }]);
    if (url.pathname === `/api/v1/connections/${connectionId}/inspection`) {
      return json(route, configuredAuthenticationInspection());
    }
    if (url.pathname === `/api/v1/connections/${connectionId}/sources`) return json(route, []);
    if (url.pathname === `/api/v1/connections/${connectionId}/configuration` && method === "PUT") {
      savedConfiguration = await route.request().postDataJSON();
      return json(route, connection);
    }
    if (url.pathname === `/api/v1/connections/${connectionId}/authentications` && method === "POST") {
      authenticationRequests += 1;
      authenticationStartedAfterSave = savedConfiguration !== undefined;
      return json(route, inputRequiredAuthentication(), 201);
    }
    return fallback(route);
  });

  await page.goto("/integrations/connections");
  await page.getByRole("button", { name: "Expand Fixture account" }).first().click();
  await expect(page.getByRole("button", { name: "Save", exact: true })).toHaveCount(0);
  const serviceUrl = page.getByLabel("Service URL");
  await expect(serviceUrl).toHaveAttribute("aria-invalid", "false");

  await page.getByRole("button", { name: "Connect", exact: true }).click();

  await expect(serviceUrl).toHaveAttribute("aria-invalid", "true");
  expect(savedConfiguration).toBeUndefined();
  expect(authenticationRequests).toBe(0);

  await serviceUrl.fill("http://localhost:8096");
  await expect(serviceUrl).toHaveAttribute("aria-invalid", "false");
  await page.getByRole("button", { name: "Connect", exact: true }).click();

  await expect.poll(() => authenticationStartedAfterSave).toBe(true);
  expect(savedConfiguration).toEqual({
    settings: [{ key: "service_url", value: { kind: "text", value: "http://localhost:8096" } }],
    secretPatches: [],
  });
});

test("connection entries retain isolated drafts and input prompts across collapse", async ({ page }) => {
  const second = { ...connection, id: "22222222-2222-2222-2222-333333333333", displayName: "Second account" };
  let inspections = 0;
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/connections")
      return json(route, [
        { ...connection, sources: [] },
        { ...second, sources: [] },
      ]);
    if (path.endsWith("/inspection")) {
      inspections += 1;
      return json(route, authenticationInspection());
    }
    if (path.endsWith("/sources")) return json(route, []);
    if (path === `/api/v1/connections/${connectionId}/authentications`)
      return json(route, inputRequiredAuthentication(), 201);
    return fallback(route);
  });
  await page.goto("/integrations/connections");
  await page.getByRole("button", { name: "Expand Fixture account" }).first().click();
  await page.getByLabel("Account name").fill("Alex");
  await page.getByRole("button", { name: "Connect", exact: true }).click();
  await page.getByLabel("Verification code").fill("123456");
  await page.getByRole("button", { name: "Expand Second account" }).first().click();
  const visibleAccount = page.getByRole("textbox", { name: "Account name" });
  await expect(visibleAccount).toHaveValue("");
  await visibleAccount.fill("Other draft");
  await page.getByRole("button", { name: "Expand Fixture account" }).first().click();
  await expect(page.getByRole("textbox", { name: "Verification code" })).toHaveValue("123456");
  await page.getByRole("button", { name: "Expand Second account" }).first().click();
  await expect(visibleAccount).toHaveValue("Other draft");
  expect(inspections).toBe(2);
  await expectNoHorizontalOverflow(page);
});

test("an unsupported sign-in response leaves a way back without polling", async ({ page }) => {
  await mockApi(page, async (route) => {
    const { pathname } = new URL(route.request().url());
    if (pathname === "/api/v1/connections") return json(route, [{ ...connection, sources: [] }]);
    if (pathname.endsWith("/inspection")) return json(route, authenticationInspection());
    if (pathname.endsWith("/sources")) return json(route, []);
    if (pathname.endsWith("/authentications"))
      return json(route, { ...waitingAuthentication(), status: "unsupported" }, 201);
    return fallback(route);
  });
  await page.goto("/integrations/connections");
  await page.getByRole("button", { name: "Expand Fixture account" }).click();
  await page.getByLabel("Account name").fill("Alex");
  await page.getByRole("button", { name: "Connect", exact: true }).click();
  await expect(page.getByText(/can't complete the provider's sign-in request/)).toBeVisible();
  await page.getByRole("button", { name: "Back to sign-in" }).click();
  await expect(page.getByLabel("Account name")).toHaveValue("");
});

test("collapsed authentication keeps polling and deletion aborts the in-flight continuation", async ({ page }) => {
  let continuationRequests = 0;
  let deleted = false;
  let releaseContinuation: () => void = () => {};
  const gate = new Promise<void>((resolve) => {
    releaseContinuation = resolve;
  });
  const continuationPath = `/api/v1/connections/${connectionId}/authentications/${authenticationId}/continuation`;
  let aborted = false;
  page.on("requestfailed", (request) => {
    if (new URL(request.url()).pathname === continuationPath) aborted = true;
  });
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/connections") return json(route, deleted ? [] : [{ ...connection, sources: [] }]);
    if (path.endsWith("/inspection")) return json(route, authenticationInspection());
    if (path.endsWith("/sources")) return json(route, []);
    if (path === `/api/v1/connections/${connectionId}/authentications`) {
      return json(route, { ...waitingAuthentication(), retryAfter: { seconds: "1", nanoseconds: 0 } }, 201);
    }
    if (path === continuationPath) {
      continuationRequests += 1;
      await gate;
      return json(route, waitingAuthentication());
    }
    if (path.endsWith("/deletion-impact")) return json(route, deletionImpact());
    if (path.endsWith("/deletion")) {
      deleted = true;
      return json(route, deletionImpact());
    }
    return fallback(route);
  });
  await page.goto("/integrations/connections");
  await page.getByRole("button", { name: "Expand Fixture account" }).first().click();
  await page.getByLabel("Account name").fill("Alex");
  await page.getByRole("button", { name: "Connect", exact: true }).click();
  await expect(page.getByText("Complete authentication with the provider.")).toBeVisible();
  await page.getByRole("button", { name: "Collapse Fixture account" }).first().click();
  await expect.poll(() => continuationRequests).toBe(1);
  await page.getByRole("button", { name: "Expand Fixture account" }).first().click();
  await expect(page.getByText("Complete authentication with the provider.")).toBeVisible();
  await page.getByRole("button", { name: "Actions for Fixture account" }).press("Enter");
  await expect(page.getByRole("menuitem", { name: "Rename" })).toBeFocused();
  await page.keyboard.press("ArrowDown");
  await expect(page.getByRole("menuitem", { name: "Disconnect" })).toBeFocused();
  await page.keyboard.press("Enter");
  await page.getByRole("checkbox", { name: /Forget this connection/ }).check();
  await page.getByRole("button", { name: "Forget permanently" }).focus();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("button", { name: "Expand Fixture account" })).toHaveCount(0);
  await expect(page.getByRole("button", { name: "New connection" }).first()).toBeFocused();
  await expect.poll(() => aborted).toBe(true);
  releaseContinuation();
  await page.evaluate(() => new Promise<void>((resolve) => window.setTimeout(resolve, 400)));
  expect(continuationRequests).toBe(1);
  await expect(page.getByRole("alert")).toHaveCount(0);
});

for (const failure of ["continuation", "cancellation"] as const) {
  test(`waiting authentication resumes polling after ${failure} failure`, async ({ page }) => {
    let continuations = 0;
    let cancellationAttempted = false;
    let pollingStarted = false;
    let releasePoll: () => void = () => {};
    const pendingPoll = new Promise<void>((resolve) => {
      releasePoll = resolve;
    });
    await mockApi(page, async (route) => {
      const path = new URL(route.request().url()).pathname;
      if (path === "/api/v1/connections") return json(route, [{ ...connection, sources: [] }]);
      if (path.endsWith("/inspection")) return json(route, authenticationInspection());
      if (path.endsWith("/sources")) return json(route, []);
      if (path.endsWith("/authentications")) return json(route, waitingAuthentication(), 201);
      if (path.endsWith("/cancellation")) {
        cancellationAttempted = true;
        return apiError(route, 503, "retry", "Cancellation temporarily failed");
      }
      if (path.endsWith("/continuation")) {
        if (failure === "cancellation" && !cancellationAttempted) {
          pollingStarted = true;
          await pendingPoll;
          return json(route, waitingAuthentication());
        }
        continuations += 1;
        if (failure === "continuation" && continuations === 1)
          return apiError(route, 503, "retry", "Continuation temporarily failed");
        return json(route, { ...waitingAuthentication(), status: "cancelled", prompt: null });
      }
      return fallback(route);
    });
    await page.goto("/integrations/connections");
    await page.getByRole("button", { name: "Expand Fixture account" }).first().click();
    await page.getByLabel("Account name").fill("Alex");
    await page.getByRole("button", { name: "Connect", exact: true }).click();
    if (failure === "cancellation") {
      await expect.poll(() => pollingStarted).toBe(true);
      await page.getByRole("button", { name: "Cancel", exact: true }).click();
      releasePoll();
    }
    await expect(page.getByRole("alert")).toContainText("temporarily failed");
    await expect(page.getByText("Authentication cancelled.")).toBeVisible();
    expect(continuations).toBe(failure === "continuation" ? 2 : 1);
  });
}

test("an unavailable authentication stops polling and can start a new session", async ({ page }) => {
  await page.clock.install();
  const replacement = "00000000-0000-0000-0000-000000000099";
  const continuations: string[] = [];
  let starts = 0;
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/connections") return json(route, [{ ...connection, sources: [] }]);
    if (path.endsWith("/inspection")) return json(route, authenticationInspection());
    if (path.endsWith("/sources")) return json(route, []);
    if (path.endsWith("/authentications")) {
      starts += 1;
      return json(route, starts === 1 ? waitingAuthentication() : { ...waitingAuthentication(), id: replacement }, 201);
    }
    if (path.endsWith("/continuation")) {
      continuations.push(path.split("/").at(-2)!);
      if (continuations.at(-1) === authenticationId)
        return apiError(route, 409, "authentication_session_unavailable", "Authentication process unavailable");
      return json(route, { ...waitingAuthentication(), id: replacement, status: "cancelled", prompt: null });
    }
    return fallback(route);
  });
  await page.goto("/integrations/connections");
  await page.getByRole("button", { name: "Expand Fixture account" }).first().click();
  const connect = page.getByRole("button", { name: "Connect", exact: true });
  await page.getByLabel("Account name").fill("Alex");
  await connect.click();
  await expect(page.getByRole("alert")).toContainText("Select Connect to start again.");
  await expect(page.getByRole("button", { name: "Check sign-in" })).toBeHidden();
  await page.clock.runFor(3000);
  expect(continuations).toEqual([authenticationId]);
  await page.getByLabel("Account name").fill("Alex");
  await connect.click();
  await expect(page.getByText("Authentication cancelled.")).toBeVisible();
  expect(starts).toBe(2);
  expect(continuations).toEqual([authenticationId, replacement]);
});

test("approval, profile selection and a secret prompt finish before discovery", async ({ page }) => {
  const requests: unknown[] = [];
  let discoveries = 0;
  await mockApi(page, async (route) => {
    const request = route.request();
    const path = new URL(request.url()).pathname;
    if (path === "/api/v1/connections") return json(route, [{ ...connection, status: "pending", sources: [] }]);
    if (path.endsWith("/inspection")) return json(route, { ...configuredAuthenticationInspection(), fields: [] });
    if (path.endsWith("/authentications")) {
      const step = waitingAuthentication();
      step.prompt.verificationUrl = "https://example.org/authorize";
      return json(route, step, 201);
    }
    if (path.endsWith("/continuation")) {
      requests.push(request.postDataJSON().values);
      if (requests.length === 3) return json(route, completedAuthentication());
      const step = inputRequiredAuthentication();
      const profile = {
        ...adapterField("profile", "Profile"),
        optionsOnly: true,
        options: ["Owner", "Alex"].map((displayName) => ({ displayName, value: { kind: "text", value: displayName } })),
      };
      const field = requests.length === 1 ? profile : { ...adapterField("pin", "Profile PIN"), secret: true };
      return json(route, { ...step, prompt: { ...step.prompt, fields: [field] } });
    }
    if (path.endsWith("/discovery") && request.method() === "POST") {
      discoveries += 1;
      return json(route, discovery("succeeded", true), 202);
    }
    if (path.endsWith("/sources")) return json(route, [{ ...source, accountDisplayName: "Alex" }]);
    return fallback(route);
  });
  await page.goto("/integrations/connections");
  await page.getByRole("button", { name: "Expand Fixture account" }).first().click();
  await page.getByRole("button", { name: "Connect", exact: true }).click();
  await page.getByRole("combobox", { name: "Profile" }).click();
  await page.getByRole("option", { name: "Alex" }).click();
  const submit = page.getByRole("button", { name: "Continue", exact: true });
  await submit.click();
  const pin = page.getByLabel("Profile PIN");
  await expect(pin).toHaveAttribute("type", "password");
  await pin.fill("0123");
  expect(discoveries).toBe(0);
  await submit.click();
  await expect(page.getByText("Connected as Alex")).toBeVisible();
  await expect(page.getByRole("button", { name: "Save", exact: true })).toHaveCount(0);
  await page.getByRole("button", { name: "Sign in again" }).click();
  expect(discoveries).toBe(1);
  expect(requests).toEqual([
    [],
    [{ key: "profile", value: { kind: "text", value: "Alex" } }],
    [{ key: "pin", value: { kind: "text", value: "0123" } }],
  ]);
  await expect(page.getByRole("button", { name: "Connect", exact: true })).toBeVisible();
  await expectNoHorizontalOverflow(page);
});
