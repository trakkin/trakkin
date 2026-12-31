import { utf8Hex } from "#/lib/api/scalars.ts";
import { deletionImpact, configurationInspection, adapterField } from "#tests/e2e/connections/fixtures.ts";
import { communitySource } from "#tests/e2e/providers/fixtures.ts";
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
  discovery,
  timestamp,
} from "#tests/support/api.ts";
import { expect, expectNoHorizontalOverflow, test } from "#tests/support/app.ts";

test("shows connections without per-library reads or preloading provider choices", async ({ page }) => {
  const requests: string[] = [];
  await mockApi(page, async (route) => {
    const url = new URL(route.request().url());
    if (/^\/api\/v1\/(connections|providers|provider-sources)(\/|$)/.test(url.pathname)) requests.push(url.pathname);
    if (url.pathname === "/api/v1/connections") return json(route, [{ ...connection, sources: [source] }]);
    return fallback(route);
  });

  await page.goto("/integrations/connections");
  const row = page.getByRole("listitem", { name: connection.displayName });
  await expect(row.getByText("Connected", { exact: true })).toBeVisible();
  await expect(row.getByRole("button", { name: "Actions for Fixture account" })).toBeEnabled();
  await expect(page.getByText("Setup required", { exact: true })).toHaveCount(0);
  expect(requests).toEqual(["/api/v1/connections"]);
});

test("creates and edits active provider connections without stale command state", async ({ page }) => {
  const archiveConnectionId = "22222222-2222-2222-2222-333333333333";
  const archiveConnection = { ...connection, id: archiveConnectionId, displayName: "Archive fixture" };
  let createdDisplayName = "";
  let createdProviderId = "";
  let renamedDisplayName = "";
  let connectionDirectoryRequests = 0;
  let renameRequested = false;
  let releaseRename: () => void = () => {};
  const renameGate = new Promise<void>((resolve) => {
    releaseRename = resolve;
  });
  let deletionRequested = false;
  let releaseDeletion: () => void = () => {};
  const deletionGate = new Promise<void>((resolve) => {
    releaseDeletion = resolve;
  });
  let archiveCreateRequested = false;
  let releaseArchiveCreate: () => void = () => {};
  const archiveCreateGate = new Promise<void>((resolve) => {
    releaseArchiveCreate = resolve;
  });
  await mockApi(page, async (route) => {
    const url = new URL(route.request().url());
    const method = route.request().method();
    if (url.pathname === "/api/v1/providers" && method === "GET") {
      return json(route, [
        {
          providerId: "org.example.provider",
          sourceId: "88888888-8888-4888-8888-888888888888",
          name: "Example provider",
          description: "Example active provider",
          version: "2.0.0",
          platform: "linux/amd64",
          indexDigest: `sha256:${"a".repeat(64)}`,
          binaryDigest: `sha256:${"b".repeat(64)}`,
          updatePolicy: "manual",
          availableUpdate: null,
          lastUpdateError: null,
          installedAt: timestamp,
          updatedAt: timestamp,
        },
      ]);
    }
    if (url.pathname === "/api/v1/connections" && method === "GET") {
      connectionDirectoryRequests += 1;
      if (connectionDirectoryRequests === 1) {
        return apiError(route, 503, "connections_unavailable", "Connection directory is temporarily unavailable");
      }
      return json(route, []);
    }
    if (url.pathname === "/api/v1/connections" && method === "POST") {
      const body = route.request().postDataJSON() as { displayName: string; providerId: string };
      if (body.displayName === archiveConnection.displayName) {
        archiveCreateRequested = true;
        await archiveCreateGate;
        return json(route, archiveConnection, 201);
      }
      createdDisplayName = body.displayName;
      createdProviderId = body.providerId;
      return json(
        route,
        { ...connection, providerId: body.providerId, displayName: body.displayName, status: "pending" },
        201,
      );
    }
    if (url.pathname === `/api/v1/connections/${connectionId}` && method === "PATCH") {
      renamedDisplayName = (route.request().postDataJSON() as { displayName: string }).displayName;
      renameRequested = true;
      await renameGate;
      return json(route, { ...connection, displayName: renamedDisplayName });
    }
    if (
      url.pathname === `/api/v1/connections/${connectionId}/deletion-impact` ||
      url.pathname === `/api/v1/connections/${archiveConnectionId}/deletion-impact`
    ) {
      return json(route, deletionImpact());
    }
    if (url.pathname === `/api/v1/connections/${connectionId}/deletion` && method === "POST") {
      deletionRequested = true;
      await deletionGate;
      return json(route, deletionImpact());
    }
    if (url.pathname === `/api/v1/connections/${connectionId}/inspection`) {
      return json(route, {
        fields: [],
        settings: [],
        configuredSecretKeys: [],
        fieldProblems: [],
        authenticationMethods: [],
      });
    }
    if (url.pathname === `/api/v1/connections/${archiveConnectionId}/inspection`) {
      return json(route, {
        fields: [],
        settings: [],
        configuredSecretKeys: [],
        fieldProblems: [],
        authenticationMethods: [],
      });
    }
    if (url.pathname === `/api/v1/connections/${connectionId}/sources`) return json(route, []);
    if (url.pathname === `/api/v1/connections/${archiveConnectionId}/sources`) return json(route, []);
    return fallback(route);
  });

  await page.goto("/integrations/connections");
  const directoryError = page.getByRole("alert").filter({ hasText: "Connection directory is temporarily unavailable" });
  await expect(directoryError).toBeVisible();
  await expect(page.getByRole("region", { name: "New connection", exact: true })).toHaveCount(0);
  await directoryError.getByRole("button", { name: "Retry" }).click();
  await expect.poll(() => connectionDirectoryRequests).toBe(2);
  await page.getByRole("button", { name: "New connection", exact: true }).first().click();
  await expect(page.getByLabel("Provider")).toHaveText("Example provider 2.0.0");
  await expect(page.getByLabel("Fixture token")).toHaveCount(0);
  await page.getByLabel("Connection name").fill("Fixture account");
  await page.getByRole("button", { name: "Continue" }).click();

  await expect(page.getByRole("button", { name: "Collapse Fixture account" }).first()).toBeVisible();
  expect(createdDisplayName).toBe("Fixture account");
  expect(createdProviderId).toBe("org.example.provider");
  await expectNoHorizontalOverflow(page);

  await page.getByRole("button", { name: "New connection" }).click();
  await page.getByLabel("Connection name").fill(archiveConnection.displayName);
  await page.getByRole("button", { name: "Continue" }).click();
  await expect.poll(() => archiveCreateRequested).toBe(true);
  await page.getByRole("button", { name: "Close new connection" }).click();
  await page.getByRole("button", { name: "New connection" }).click();
  const currentComposerDraft = page.getByLabel("Connection name");
  await currentComposerDraft.fill("Current connection draft");
  await expect(page.getByRole("button", { name: "Continue" })).toBeEnabled();
  const archiveCreateResponse = page.waitForResponse(
    (response) => new URL(response.url()).pathname === "/api/v1/connections" && response.request().method() === "POST",
  );
  releaseArchiveCreate();
  await archiveCreateResponse;
  await page.evaluate(
    () => new Promise<void>((resolve) => requestAnimationFrame(() => requestAnimationFrame(() => resolve()))),
  );
  await expect(page.getByRole("button", { name: "Expand Archive fixture" }).first()).toBeVisible();
  await expect(currentComposerDraft).toHaveValue("Current connection draft");
  await expect(page.getByRole("button", { name: "Continue" })).toBeEnabled();
  await page.getByRole("button", { name: "Close" }).click();

  await page.getByRole("button", { name: "Actions for Fixture account" }).click();
  await page.getByRole("menuitem", { name: "Rename" }).click();
  const renameDrawer = page.getByRole("dialog", { name: "Rename connection" });
  const name = renameDrawer.getByRole("textbox", { name: "Name" });
  const saveName = renameDrawer.getByRole("button", { name: "Save connection name" });
  await expect(name).toBeFocused();
  await expect(name).toHaveValue("Fixture account");
  await expect(saveName).toBeDisabled();
  await name.fill("  Renamed fixture  ");
  await saveName.click();
  await expect.poll(() => renameRequested).toBe(true);
  await expect(name).toBeDisabled();
  await expect(renameDrawer.getByRole("button", { name: "Cancel" })).toBeDisabled();
  await page.keyboard.press("Escape");
  await expect(renameDrawer).toBeVisible();
  const renameResponse = page.waitForResponse(
    (response) =>
      new URL(response.url()).pathname === `/api/v1/connections/${connectionId}` &&
      response.request().method() === "PATCH",
  );
  releaseRename();
  await renameResponse;
  await expect(renameDrawer).toBeHidden();
  await expect(page.getByRole("button", { name: "Actions for Renamed fixture" })).toBeFocused();
  await expect(page.getByText("Renamed fixture", { exact: true })).toBeVisible();
  expect(renamedDisplayName).toBe("Renamed fixture");
  const archiveActions = page.getByRole("button", { name: "Actions for Archive fixture" });
  await archiveActions.click();
  await page.getByRole("menuitem", { name: "Rename" }).click();
  await expect(name).toHaveValue("Archive fixture");
  await name.fill("Current archive draft");
  await expect(saveName).toBeEnabled();
  await renameDrawer.getByRole("button", { name: "Cancel" }).click();
  await expect(archiveActions).toBeFocused();

  await page.getByRole("button", { name: "Actions for Renamed fixture" }).click();
  await page.getByRole("menuitem", { name: "Disconnect" }).click();
  await expect(page.getByRole("alertdialog", { name: "Disconnect Renamed fixture?" })).toBeVisible();
  await page.getByRole("checkbox", { name: /Forget this connection/ }).check();
  await page.getByRole("button", { name: "Forget permanently" }).click();
  await expect.poll(() => deletionRequested).toBe(true);
  await page.getByRole("button", { name: "Cancel" }).click();
  await page.getByRole("button", { name: "Actions for Archive fixture" }).click();
  await page.getByRole("menuitem", { name: "Disconnect" }).click();
  const archiveDeletionDialog = page.getByRole("alertdialog", { name: "Disconnect Archive fixture?" });
  await expect(archiveDeletionDialog).toContainText("Saved credentials will be deleted.");
  await expect(archiveDeletionDialog.getByRole("button", { name: "Disconnect" })).toBeEnabled();
  const deletionResponse = page.waitForResponse(
    (response) =>
      new URL(response.url()).pathname === `/api/v1/connections/${connectionId}/deletion` &&
      response.request().method() === "POST",
  );
  releaseDeletion();
  await deletionResponse;
  await page.evaluate(
    () => new Promise<void>((resolve) => requestAnimationFrame(() => requestAnimationFrame(() => resolve()))),
  );
  await expect(page.getByText("Renamed fixture", { exact: true })).toHaveCount(0);
  await expect(archiveDeletionDialog).toBeVisible();
  await expect(archiveDeletionDialog).toContainText("Saved credentials will be deleted.");
  await expect(archiveDeletionDialog.getByRole("button", { name: "Disconnect" })).toBeEnabled();
  await page.getByRole("button", { name: "Cancel" }).click();
  await expectNoHorizontalOverflow(page);
});

test("explains unavailable service choices before creating a connection", async ({ page }) => {
  await mockApi(page, async (route) => {
    const url = new URL(route.request().url());
    if (url.pathname === "/api/v1/connections") return json(route, []);
    if (url.pathname === "/api/v1/providers") return json(route, []);
    return fallback(route);
  });

  await page.goto("/integrations/connections");

  await page.getByRole("button", { name: "New connection", exact: true }).first().click();
  await expect(page.getByRole("region", { name: "New connection", exact: true })).toContainText(
    "No providers available.",
  );
  await expect(page.getByRole("link", { name: "provider sources" })).toHaveAttribute("href", "/integrations/sources");
  await expect(page.getByRole("button", { name: "Continue", exact: true })).toBeDisabled();
  await expectNoHorizontalOverflow(page);
});

test("uses published IDs for providers available before installation", async ({ page }) => {
  const sourceId = "e0aa7b5b-0de4-46b4-ad67-db794eb07a8b";
  const providerId = "org.example.library";
  const otherProviderId = "org.example.catalog";
  const otherId = `${sourceId}/${otherProviderId}`;
  const qualifiedId = `${sourceId}/${providerId}`;
  const displayName = "My library";
  const indexDigest = `sha256:${"a".repeat(64)}`;
  await mockApi(page, async (route) => {
    const request = route.request();
    const url = new URL(request.url());
    if (url.pathname === "/api/v1/providers" && request.method() === "POST") {
      expect(request.postDataJSON()).toMatchObject({
        sourceId,
        providerId: qualifiedId,
        version: "1.0.0",
        updatePolicy: "manual",
        indexDigest,
      });
      return json(route, { providerId: qualifiedId, name: "Library provider" }, 201);
    }
    if (url.pathname === "/api/v1/connections" && request.method() === "POST") {
      expect(request.postDataJSON()).toMatchObject({ providerId: qualifiedId, displayName });
      return json(route, { ...connection, providerId: qualifiedId, displayName }, 201);
    }
    if (url.pathname === "/api/v1/connections" || url.pathname === "/api/v1/providers") return json(route, []);
    if (url.pathname === `/api/v1/connections/${connectionId}/inspection` && request.method() === "GET")
      return json(route, configurationInspection("v1"));
    const inspected = [qualifiedId, otherId].find(
      (id) =>
        url.pathname === `/api/v1/provider-sources/${sourceId}/providers/${encodeURIComponent(id)}/releases/1.0.0`,
    );
    if (inspected)
      return json(route, {
        providerId: inspected,
        version: "1.0.0",
        platform: "linux/amd64",
        platforms: ["linux/amd64"],
        protocol: "^1.0",
        compatibility: "compatible",
        indexDigest: inspected === qualifiedId ? indexDigest : `sha256:${"b".repeat(64)}`,
      });
    if (url.pathname === "/api/v1/provider-sources")
      return json(route, [
        {
          ...communitySource,
          id: sourceId,
          repositoryUrl: "http://127.0.0.1:5000/trakkin/providers",
          availableProviders: [
            { providerId: otherId, versions: ["1.0.0"] },
            { providerId: qualifiedId, versions: ["1.0.0"] },
          ],
        },
      ]);
    return fallback(route);
  });

  await page.goto("/integrations/connections");
  await page.getByRole("button", { name: "New connection", exact: true }).first().click();

  const provider = page.getByRole("combobox", { name: "Provider", exact: true });
  await expect(provider).toHaveText(otherProviderId);
  await provider.press("Enter");
  await expect(page.getByRole("option", { name: otherProviderId, exact: true })).toBeVisible();
  await provider.press("Escape");
  await expect(provider).toBeFocused();

  await provider.click();
  await page.getByRole("option", { name: providerId, exact: true }).click();
  await expect(provider).toHaveText(providerId);
  await expect(page.getByText(/Publisher not verified/)).toBeVisible();
  await expect(page.getByText(indexDigest, { exact: true })).toBeVisible();
  await expect(page.getByRole("switch", { name: "Automatic verified updates" })).toBeDisabled();
  await page.getByLabel("Connection name").fill(displayName);
  await page.getByRole("button", { name: "Continue", exact: true }).click();
  await expect(page.getByText(displayName, { exact: true })).toBeVisible();
});

test("a concurrent installation cannot substitute a different release during connection setup", async ({ page }) => {
  const sourceId = "e0aa7b5b-0de4-46b4-ad67-db794eb07a8b";
  const providerId = sourceId + "/org.example.library";
  const indexDigest = "sha256:" + "a".repeat(64);
  let changed = false;
  let writes = 0;
  await mockApi(page, async (route) => {
    const request = route.request();
    const path = new URL(request.url()).pathname;
    if (request.method() === "POST") writes++;
    if (path === "/api/v1/connections") return json(route, []);
    if (path === "/api/v1/providers")
      return json(route, changed ? [{ providerId, indexDigest: "sha256:" + "b".repeat(64) }] : []);
    if (path.endsWith("/releases/1.0.0"))
      return json(route, {
        providerId,
        version: "1.0.0",
        platform: "linux/amd64",
        platforms: ["linux/amd64"],
        protocol: "^1.0",
        compatibility: "compatible",
        indexDigest,
        publisher: "Library publisher",
      });
    if (path === "/api/v1/provider-sources")
      return json(route, [
        {
          ...communitySource,
          id: sourceId,
          repositoryUrl: "https://registry.example/providers",
          availableProviders: [{ providerId, versions: ["1.0.0"] }],
        },
      ]);
    return fallback(route);
  });
  await page.goto("/integrations/connections");
  await page.getByRole("button", { name: "New connection", exact: true }).first().click();
  await expect(page.getByText(indexDigest, { exact: true })).toBeVisible();
  await expect(page.getByRole("switch", { name: "Automatic verified updates" })).toBeChecked();
  await page.getByLabel("Connection name").fill("Test");
  changed = true;
  await page.getByRole("button", { name: "Continue", exact: true }).click();
  await expect(page.getByText(/A different release has been installed/)).toBeVisible();
  expect(writes).toBe(0);
});

test("keeps retained active providers selectable after catalog removal", async ({ page }) => {
  const sourceId = "88888888-8888-4888-8888-888888888888";
  const publishedId = "org.example.catalog";
  const retainedProviderId = `${sourceId}/${publishedId}`;
  await mockApi(page, async (route) => {
    const url = new URL(route.request().url());
    if (url.pathname === "/api/v1/connections") return json(route, []);
    if (url.pathname === "/api/v1/providers") {
      return json(route, [
        {
          providerId: retainedProviderId,
          sourceId,
          name: null,
          description: null,
          version: "2.0.0",
          platform: "linux/amd64",
          indexDigest: `sha256:${"a".repeat(64)}`,
          binaryDigest: `sha256:${"b".repeat(64)}`,
          updatePolicy: "manual",
          availableUpdate: null,
          lastUpdateError: null,
          installedAt: "2030-01-02T03:04:05Z",
          updatedAt: "2030-01-02T03:04:05Z",
        },
      ]);
    }
    return fallback(route);
  });

  await page.goto("/integrations/connections");

  await page.getByRole("button", { name: "New connection", exact: true }).first().click();
  await expect(page.getByLabel("Provider")).toHaveText(`${publishedId} 2.0.0`);
  await page.getByLabel("Connection name").fill("Retained provider");
  await expect(page.getByRole("button", { name: "Continue" })).toBeEnabled();
  await expectNoHorizontalOverflow(page);
});

test("Library user remains a disabled selector before sign-in", async ({ page }) => {
  await mockApi(page, async (route) => {
    const url = new URL(route.request().url());
    if (url.pathname === "/api/v1/connections") return json(route, [{ ...connection, sources: [] }]);
    if (url.pathname === `/api/v1/connections/${connectionId}/sources`) return json(route, []);
    if (url.pathname.endsWith("/inspection"))
      return json(route, {
        fields: [
          {
            ...adapterField("user_id", "Library user"),
            valueKind: "integer",
            required: false,
            optionsOnly: true,
            placeholder: "Sign in to load Library users",
          },
        ],
        settings: [],
        configuredSecretKeys: [],
        fieldProblems: [],
        authenticationMethods: [],
      });
    return fallback(route);
  });
  await page.goto("/integrations/connections");
  await page.getByRole("button", { name: "Expand Fixture account" }).first().click();
  const selector = page.getByRole("combobox", { name: "Library user", exact: true });
  await expect(selector).toBeVisible();
  await expect(selector).toBeDisabled();
  await expect(selector).toContainText("Sign in to load Library users");
  await expect(page.getByRole("spinbutton", { name: "Library user" })).toHaveCount(0);
  await expectNoHorizontalOverflow(page);
});

for (const administrator of [true, false]) {
  test(`${administrator ? "admins select any server user" : "non-admins have a locked signed-in user"} in connection settings`, async ({
    page,
  }) => {
    let selected = administrator ? "1" : "7";
    let saved: { settings: Array<{ key: string; value: { kind: string; value: string } }> } | undefined;
    await mockApi(page, async (route) => {
      const url = new URL(route.request().url());
      if (url.pathname === "/api/v1/connections") return json(route, [{ ...connection, sources: [] }]);
      if (url.pathname === `/api/v1/connections/${connectionId}/sources`) return json(route, []);
      if (url.pathname.endsWith("/inspection"))
        return json(route, {
          fields: [
            {
              ...adapterField("user_id", "Library user"),
              optionsOnly: true,
              valueKind: "integer",
              defaultValue: { kind: "integer", value: selected },
              options: (administrator
                ? [
                    ["1", "Owner"],
                    ["7", "Managed member"],
                    ["9", "Shared member"],
                  ]
                : [["7", "Member"]]
              ).map(([value, displayName]) => ({ displayName, value: { kind: "integer", value } })),
            },
          ],
          settings: [],
          configuredSecretKeys: ["account_token"],
          fieldProblems: [],
          authenticationMethods: [],
        });
      if (url.pathname.endsWith("/configuration") && route.request().method() === "PUT") {
        saved = route.request().postDataJSON();
        selected = saved!.settings.find((setting) => setting.key === "user_id")!.value.value;
        return json(route, connection);
      }
      if (url.pathname === `/api/v1/connections/${connectionId}/discovery` && route.request().method() === "POST")
        return json(route, discovery("succeeded", true), 202);
      return fallback(route);
    });
    await page.goto("/integrations/connections");
    await page.getByRole("button", { name: "Expand Fixture account" }).first().click();
    const selector = page.getByRole("combobox", { name: "Library user", exact: true });
    if (administrator) {
      await expect(selector).toBeEnabled();
      await selector.click();
      await page.getByRole("option", { name: "Shared member", exact: true }).click();
      await page.getByRole("button", { name: "Save", exact: true }).click();
      await expect
        .poll(() => saved?.settings.find((setting) => setting.key === "user_id"))
        .toEqual({ key: "user_id", value: { kind: "integer", value: "9" } });
      await expect(selector).toContainText("Shared member");
    } else {
      await expect(selector).toBeDisabled();
      await expect(selector).toContainText("Member");
    }
    await expectNoHorizontalOverflow(page);
  });
}

test("saving preserves newer drafts, protects stored secrets, and restores scanning", async ({ page }) => {
  let revision = "v2";
  let ready = true;
  let rediscovered = false;
  let scans = 0;
  let releaseSave: () => void = () => {};
  const saveGate = new Promise<void>((resolve) => {
    releaseSave = resolve;
  });
  let reconfiguration:
    | {
        settings: Array<{ key: string; value: { kind: string; value: string } }>;
        secretPatches: Array<{ key: string; value: string }>;
      }
    | undefined;
  await mockApi(page, async (route) => {
    const url = new URL(route.request().url());
    const method = route.request().method();
    if (url.pathname === "/api/v1/connections" && method === "GET")
      return json(route, [
        { ...connection, status: ready ? "ready" : "pending", sources: rediscovered ? [source] : [] },
      ]);
    if (url.pathname === `/api/v1/connections/${connectionId}/inspection` && method === "GET") {
      return json(route, configurationInspection(revision));
    }
    if (url.pathname === `/api/v1/connections/${connectionId}/configuration` && method === "PUT") {
      reconfiguration = route.request().postDataJSON() as typeof reconfiguration;
      revision = reconfiguration?.settings[0]?.value.value ?? revision;
      ready = false;
      await saveGate;
      return json(route, { ...connection, status: "pending" });
    }
    if (url.pathname === `/api/v1/connections/${connectionId}/discovery` && method === "POST") {
      ready = true;
      rediscovered = true;
      return json(route, discovery("succeeded", true));
    }
    if (url.pathname === `/api/v1/connections/${connectionId}/sources`) {
      if (method === "PUT" && route.request().postDataJSON().scan) {
        if (!ready) return apiError(route, 409, "task_resource_unavailable", "Connection is not ready");
        scans += 1;
      }
      return json(route, rediscovered ? [source] : []);
    }
    if (url.pathname === `/api/v1/sources/${sourceId}/scans/latest`) return json(route, refreshScan());
    return fallback(route);
  });

  await page.goto("/integrations/connections");
  await page.getByRole("button", { name: "Expand Fixture account" }).first().click();
  await expect(page.getByLabel("Catalog revision")).toHaveText("Revision v2");
  await expect(page.getByLabel("API token")).toHaveValue("");
  await expect(page.getByText("Secret saved", { exact: true })).toBeVisible();
  await expect(page.getByLabel("API token")).toHaveAttribute("placeholder", "Enter replacement");
  await page.getByLabel("Catalog revision").click();
  await page.getByRole("option", { name: "Revision v1", exact: true }).click();
  await page.getByLabel("API token").fill("replacement-secret");
  await page.getByRole("button", { name: "Save", exact: true }).click();

  await expect
    .poll(() => reconfiguration?.settings[0])
    .toEqual({
      key: "revision",
      value: { kind: "text", value: "v1" },
    });
  expect(reconfiguration?.secretPatches).toEqual([{ key: "api_token", value: utf8Hex("replacement-secret") }]);
  await page.getByLabel("Catalog revision").click();
  await page.getByRole("option", { name: "Revision v2", exact: true }).click();
  await page.getByLabel("API token").fill("newer-secret");
  releaseSave();
  await expect(page.getByRole("button", { name: "Save", exact: true })).toBeEnabled();
  await expect(page.getByLabel("Catalog revision")).toHaveText("Revision v2");
  await expect(page.getByLabel("API token")).toHaveValue("newer-secret");
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect.poll(() => reconfiguration?.settings[0]?.value.value).toBe("v2");
  expect(reconfiguration?.secretPatches).toEqual([{ key: "api_token", value: utf8Hex("newer-secret") }]);
  await expect(page.getByLabel("API token")).toHaveValue("");
  await expect.poll(() => rediscovered).toBe(true);
  await page.getByRole("tab", { name: /Libraries/ }).click();
  await page.getByRole("button", { name: "Save and scan", exact: true }).click();
  await expect.poll(() => scans).toBe(1);
  await expect(page.getByText("Selection saved. Scanned 1 library.", { exact: true })).toBeVisible();
  await expectNoHorizontalOverflow(page);
});

test("configuration success preserves a completed rename and a newer draft", async ({ page }) => {
  let saving = false;
  let releaseSave: () => void = () => {};
  const gate = new Promise<void>((resolve) => {
    releaseSave = resolve;
  });
  let saved: { secretPatches: unknown[] } | undefined;
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/connections") return json(route, [{ ...connection, sources: [] }]);
    if (path.endsWith("/sources")) return json(route, []);
    if (path.endsWith("/inspection")) return json(route, configurationInspection("v1"));
    if (path === `/api/v1/connections/${connectionId}` && route.request().method() === "PATCH") {
      return json(route, { ...connection, displayName: "Newer name" });
    }
    if (path.endsWith("/configuration")) {
      saved = route.request().postDataJSON();
      saving = true;
      await gate;
      return json(route, { ...connection, status: "unavailable" });
    }
    if (path === `/api/v1/connections/${connectionId}/discovery` && route.request().method() === "POST")
      return json(route, discovery("failed", true), 202);
    return fallback(route);
  });
  await page.goto("/integrations/connections");
  await page.getByRole("button", { name: "Expand Fixture account" }).first().click();
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect.poll(() => saving).toBe(true);
  expect(saved?.secretPatches).toEqual([]);
  await page.getByLabel("API token").fill("Newer replacement");
  await page.getByRole("button", { name: "Actions for Fixture account" }).click();
  await page.getByRole("menuitem", { name: "Rename" }).click();
  await page.getByRole("dialog", { name: "Rename connection" }).getByLabel("Name").fill("Newer name");
  await page.getByRole("button", { name: "Save connection name" }).click();
  await expect(page.getByText("Newer name", { exact: true })).toBeVisible();
  releaseSave();
  await expect(page.getByText("Unavailable", { exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "Save", exact: true })).toBeEnabled();
  await expect(page.getByLabel("API token")).toHaveValue("Newer replacement");
  await expect(page.getByText("Newer name", { exact: true })).toBeVisible();
});

test("creation success preserves edits made in the same open form", async ({ page }) => {
  let requested = false;
  let releaseCreate: () => void = () => {};
  const gate = new Promise<void>((resolve) => {
    releaseCreate = resolve;
  });
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/connections" && route.request().method() === "GET") return json(route, []);
    if (path === "/api/v1/connections" && route.request().method() === "POST") {
      requested = true;
      await gate;
      return json(route, connection, 201);
    }
    if (path.endsWith("/sources")) return json(route, []);
    return fallback(route);
  });
  await page.goto("/integrations/connections");
  await page.getByRole("button", { name: "New connection", exact: true }).first().click();
  await page.getByLabel("Connection name").fill("Fixture account");
  await page.getByRole("button", { name: "Continue" }).click();
  await expect.poll(() => requested).toBe(true);
  await page.getByLabel("Connection name").fill("Next connection draft");
  releaseCreate();
  await expect(page.getByRole("button", { name: "Expand Fixture account" }).first()).toBeVisible();
  await expect(page.getByLabel("Connection name")).toHaveValue("Next connection draft");
  await expect(page.getByRole("button", { name: "Continue" })).toBeEnabled();
});

test("connection status and search survive the shared heading refresh without losing a creation draft", async ({
  page,
}) => {
  const entries = [
    { ...connection, displayName: "Ready connection" },
    {
      ...connection,
      id: "22222222-2222-4222-8222-222222222223",
      displayName: "Unavailable connection",
      status: "unavailable",
    },
    {
      ...connection,
      id: "22222222-2222-4222-8222-222222222224",
      displayName: "Disabled connection",
      status: "disabled",
    },
  ];
  let reads = 0;
  let releaseRefresh: () => void = () => {};
  const refreshGate = new Promise<void>((resolve) => {
    releaseRefresh = resolve;
  });
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/connections") {
      reads += 1;
      if (reads > 1) await refreshGate;
      return json(
        route,
        entries.map((entry) => ({ ...entry, sources: [source] })),
      );
    }
    if (/\/connections\/[^/]+\/sources$/.test(path)) return json(route, [source]);
    return fallback(route);
  });
  await page.goto("/integrations/connections");
  const status = page.getByRole("combobox", { name: "Connection status", exact: true });
  await status.click();
  await page.getByRole("option", { name: "Unavailable", exact: true }).click();
  await page.getByRole("textbox", { name: "Search connections" }).fill("unavailable");
  await expect(page.getByRole("button", { name: "Unavailable connection", exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "Ready connection", exact: true })).toHaveCount(0);
  await page.getByRole("button", { name: "New connection", exact: true }).click();
  await page.getByRole("textbox", { name: "Connection name", exact: true }).fill("Unsaved draft");
  const refresh = page.getByRole("button", { name: "Refresh integrations", exact: true });
  await expect(
    page.getByRole("region", { name: "Connection filters" }).getByRole("button", { name: /Refresh/ }),
  ).toHaveCount(0);
  await refresh.click();
  await expect.poll(() => reads).toBe(2);
  await expect(refresh).toBeDisabled();
  releaseRefresh();
  await expect(refresh).toBeEnabled();
  await expect(status).toHaveText("Unavailable");
  await expect(page.getByRole("textbox", { name: "Search connections" })).toHaveValue("unavailable");
  await expect(page.getByRole("textbox", { name: "Connection name", exact: true })).toHaveValue("Unsaved draft");
  await status.click();
  await page.getByRole("option", { name: "Disabled", exact: true }).click();
  await expect(page.getByText("No matching connections", { exact: true })).toBeVisible();
  await page.getByRole("textbox", { name: "Search connections" }).clear();
  await expect(page.getByRole("button", { name: "Disabled connection", exact: true })).toBeVisible();
  await expectNoHorizontalOverflow(page);
});

test("a connection is scanned on a timer and followed in between", async ({ page }) => {
  let saved: unknown;
  let profileReads = 0;
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/connections") return json(route, [{ ...connection, sources: [source] }]);
    if (path === `/api/v1/connections/${connectionId}/inspection`)
      return json(route, {
        fields: [],
        settings: [],
        configuredSecretKeys: [],
        fieldProblems: [],
        authenticationMethods: [],
      });
    if (path === `/api/v1/sources/${sourceId}/profile`) {
      profileReads += 1;
      return json(route, { follow: "asks for new plays every 45 seconds", callbacks: false });
    }
    if (path === `/api/v1/connections/${connectionId}/checks`) {
      const checks = route.request().postDataJSON();
      if (checks.timer === "0 0 30 2 *")
        return json(
          route,
          {
            code: "invalid_field",
            message: "Check the timer",
            fieldProblems: [{ path: "timer", code: "invalid_cron", message: "No matching date." }],
          },
          400,
        );
      saved = checks;
      return json(route, { ...connection, checks });
    }
    return fallback(route);
  });
  await page.goto("/integrations/connections");
  await page.getByRole("button", { name: "Expand Fixture account" }).first().click();
  await page.getByRole("tab", { name: "Settings & account", exact: true }).click();
  const form = page.getByRole("form", { name: "Check for changes" });
  const save = form.getByRole("button", { name: "Save checks" });
  const follow = form.getByRole("checkbox", { name: "Follow changes" });
  await expect(follow).toBeChecked();
  await expect(form.getByText("Trakkin asks for new plays every 45 seconds.")).toBeVisible();
  await expect(save).toHaveCount(0);

  const expression = form.getByRole("textbox", { name: "Cron expression (UTC)" });
  const presets = form.getByRole("group", { name: "Timer presets" });
  await expect(expression).toHaveValue("0 0 * * *");
  await expect(presets.getByRole("button", { name: "Daily" })).toHaveAttribute("aria-pressed", "true");
  await presets.getByRole("button", { name: "Hourly" }).click();
  await expect(expression).toHaveValue("0 * * * *");
  await expect(form.locator("time")).toBeVisible();
  await expression.fill("0 0 3 * * *");
  await save.click();
  await expect(expression).toBeFocused();
  await expect(expression).toHaveAccessibleDescription("Enter five cron fields.");
  await expression.fill("0 0 30 2 *");
  await expect(expression).not.toHaveAttribute("aria-invalid", "true");
  await save.click();
  await expect(expression).toBeFocused();
  await expect(expression).toHaveAccessibleDescription("No matching date.");
  expect(saved).toBeUndefined();

  await expression.fill("5 7 * * 3,5");
  await expect(expression).toHaveAccessibleDescription("At 07:05, on Wednesday and Friday.");
  const fields = form.getByRole("group", { name: "Cron fields" });
  await expect(fields.getByRole("button")).toHaveText(["Minute", "Hour", "Day", "Month", "Weekday"]);
  await fields.getByRole("button", { name: "Minute", exact: true }).click();
  const picker = page.getByRole("dialog", { name: "Minute", exact: true });
  const minute = picker.getByRole("spinbutton", { name: "Minute" });
  await expect(minute).toHaveValue("5");
  await minute.fill("60");
  await expect(picker.getByRole("button", { name: "Set" })).toBeDisabled();
  await minute.fill("20");
  await minute.press("Enter");
  await expect(expression).toHaveValue("20 7 * * 3,5");
  await fields.getByRole("button", { name: "Weekday", exact: true }).click();
  await page.getByRole("dialog", { name: "Weekday" }).getByRole("button", { name: "Any (*)", exact: true }).click();
  await expect(expression).toHaveValue("20 7 * * *");
  await expectNoHorizontalOverflow(page);
  await save.click();
  await expect.poll(() => saved).toEqual({ follow: true, timer: "20 7 * * *" });
  await expect(form.getByRole("status")).toHaveText("Checks saved");
  await expect(save).toHaveCount(0);

  await presets.getByRole("button", { name: "Off" }).click();
  await expect(form.locator("time")).toHaveCount(0);
  await form.getByRole("button", { name: "Cancel" }).click();
  await expect(expression).toHaveValue("20 7 * * *");
  await expression.clear();
  await follow.uncheck();
  await save.click();
  await expect.poll(() => saved).toEqual({ follow: false, timer: null });
  await expect(form.getByRole("status")).toHaveText("Checks saved");
  await expect(save).toHaveCount(0);
  await expect(follow).not.toBeChecked();
  expect(profileReads).toBe(1);
});

test("a service that cannot be followed only offers the timer", async ({ page }) => {
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/connections")
      return json(route, [
        {
          ...connection,
          checks: { follow: true, timer: "37 14 * * *" },
          sources: [source, { ...source, id: "other" }],
        },
      ]);
    if (path.endsWith("/inspection")) return json(route, configurationInspection("v1"));
    if (path.endsWith("/profile"))
      return path.includes("other")
        ? json(route, { follow: null, callbacks: false })
        : apiError(route, 503, "provider_unavailable", "Offline");
    return fallback(route);
  });
  await page.goto("/integrations/connections");
  await page.getByRole("button", { name: "Expand Fixture account" }).first().click();
  await page.getByRole("tab", { name: "Settings & account", exact: true }).click();
  const form = page.getByRole("form", { name: "Check for changes" });
  const follow = form.getByRole("checkbox", { name: "Follow changes" });
  await expect(form.getByText("This service can't report changes between scans.")).toBeVisible();
  await expect(form.getByText("Not supported", { exact: true })).toBeVisible();
  await expect(follow).toBeDisabled();
  await expect(follow).not.toBeChecked();
  await expect(form.getByRole("button", { name: "Daily" })).toHaveAttribute("aria-pressed", "true");
  await expect(form.getByRole("button", { name: "Save checks" })).toHaveCount(0);
});
