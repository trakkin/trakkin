import { utf8Hex } from "#/lib/api/scalars.ts";
import { configurationField, inspection, savedConfiguration } from "#tests/e2e/connections/fixtures.ts";
import { apiError, mockApi, reply } from "#tests/support/api.ts";
import { expect, test } from "#tests/support/app.ts";
import { connection, discovery, library, openConnection, scan } from "#tests/support/connections.ts";

test("a field with fixed options is locked unless there is a choice", async ({ page }) => {
  const members = [
    ["1", "Owner"],
    ["7", "Managed member"],
    ["9", "Shared member"],
  ].map(([value, displayName]) => ({ displayName, value: { kind: "integer" as const, value } }));
  const field = (key: string, name: string, count: number) =>
    configurationField(key, name, {
      valueKind: "integer",
      required: false,
      optionsOnly: true,
      placeholder: "Sign in to load users",
      defaultValue: count ? members[0].value : null,
      options: members.slice(0, count),
    });
  let saved: unknown;
  await mockApi(page, {
    "GET /connections": [connection({ libraries: [] })],
    "GET /connections/*/inspect": inspection({
      fields: [field("before", "User before sign-in", 0), field("only", "Only user", 1), field("any", "Any user", 3)],
    }),
    "PUT /connections/*/configuration": ({ body }) => {
      saved = body.settings;
      return connection();
    },
    "POST /connections/*/discoveries": discovery(),
  });
  await openConnection(page);
  const user = (name: string) => page.getByRole("combobox", { name, exact: true });
  await expect(user("User before sign-in")).toBeDisabled();
  await expect(user("User before sign-in")).toContainText("Sign in to load users");
  await expect(user("Only user")).toBeDisabled();
  await expect(user("Only user")).toContainText("Owner");
  await user("Any user").click();
  await page.getByRole("option", { name: "Shared member", exact: true }).click();
  await page.getByRole("button", { name: "Save configuration", exact: true }).click();
  await expect.poll(() => saved).toContainEqual({ key: "any", value: { kind: "integer", value: "9" } });
});

test("saving keeps newer edits, protects stored secrets and lets the library scan again", async ({ page }) => {
  const saving = Promise.withResolvers<void>();
  const saves: { settings: unknown[]; secretPatches: unknown[] }[] = [];
  let ready = true;
  let scans = 0;
  await mockApi(page, {
    "GET /connections": () => [
      connection({ status: ready ? "ready" : "pending", libraries: ready ? [library()] : [] }),
    ],
    "GET /connections/*/inspect": savedConfiguration("v2"),
    "PUT /connections/*/configuration": async ({ body }) => {
      saves.push(body);
      ready = false;
      await saving.promise;
      return connection({ status: "pending" });
    },
    "POST /connections/*/discoveries": () => {
      ready = true;
      return discovery();
    },
    "GET /connections/*/libraries": [library()],
    "PUT /connections/*/libraries": ({ body }) => {
      if (!ready) return apiError(409, "task_resource_unavailable", "Connection is not ready");
      if (body.scan) scans += 1;
      return [library()];
    },
    "GET /libraries/*/scans/latest": scan(),
  });
  await openConnection(page, "Settings and account");
  const revision = page.getByLabel("Catalog revision");
  const token = page.getByLabel("API token");
  const save = page.getByRole("button", { name: "Save configuration", exact: true });
  await expect(token).toHaveValue("");
  await expect(page.getByText("Secret saved", { exact: true })).toBeVisible();
  await revision.click();
  await page.getByRole("option", { name: "Revision v1", exact: true }).click();
  await token.fill("replacement-secret");
  await save.click();
  await expect.poll(() => saves.length).toBe(1);
  await revision.click();
  await page.getByRole("option", { name: "Revision v2", exact: true }).click();
  await token.fill("newer-secret");
  saving.resolve();
  await expect(save).toBeEnabled();
  await expect(revision).toHaveText("Revision v2");
  await expect(token).toHaveValue("newer-secret");
  await save.click();
  await expect(token).toHaveValue("");
  expect(saves).toEqual(
    [
      ["v1", "replacement-secret"],
      ["v2", "newer-secret"],
    ].map(([value, secret]) => ({
      settings: [{ key: "revision", value: { kind: "text", value } }],
      secretPatches: [{ key: "api_token", value: utf8Hex(secret) }],
    })),
  );
  await page.getByRole("tab", { name: /Libraries/ }).click();
  await page.getByRole("button", { name: "Scan all", exact: true }).click();
  await expect(page.getByText("Scanned 1 library.", { exact: true })).toBeVisible();
  expect(scans).toBe(1);
});

test("a timer can run alongside automatic scanning", async ({ page }) => {
  let saved: unknown;
  await mockApi(page, {
    "GET /connections": [connection()],
    "GET /libraries/*/profile": { follow: "asks for new plays every 45 seconds", callbacks: false },
    "PUT /connections/*/checks": ({ body }) => {
      if (body.timer === "0 0 30 2 *") {
        const fieldProblems = [{ path: "timer", code: "invalid_cron", message: "No matching date." }];
        return reply({ status: 400, json: { code: "invalid_field", message: "Check the timer", fieldProblems } });
      }
      saved = body;
      return connection({ checks: body });
    },
  });
  await openConnection(page, "Settings and account");
  const form = page.getByRole("form", { name: "Check for changes" });
  const save = form.getByRole("button", { name: "Save checks" });
  const automatic = form.getByRole("checkbox", { name: "Automatic scanning" });
  const expression = form.getByRole("textbox", { name: "Cron expression (UTC)" });
  await expect(automatic).toBeChecked();
  await expect(form.getByText("Between scans, Trakkin asks for new plays every 45 seconds.")).toBeVisible();
  await expect(save).toHaveCount(0);

  await form.getByRole("button", { name: "Hourly" }).click();
  await expect(expression).toHaveValue("0 * * * *");
  await expression.fill("0 0 3 * * *");
  await save.click();
  await expect(expression).toBeFocused();
  await expect(expression).toHaveAccessibleDescription("Enter five cron fields.");
  await expression.fill("0 0 30 2 *");
  await save.click();
  await expect(expression).toHaveAccessibleDescription("No matching date.");
  expect(saved).toBeUndefined();

  await expression.fill("5 7 * * 3,5");
  await form.getByRole("button", { name: "Minute", exact: true }).click();
  const minute = page.getByRole("dialog", { name: "Minute" }).getByRole("spinbutton", { name: "Minute" });
  await minute.fill("20");
  await minute.press("Enter");
  await expect(expression).toHaveValue("20 7 * * 3,5");
  await save.click();
  await expect(save).toHaveCount(0);
  expect(saved).toEqual({ automatic: true, timer: "20 7 * * 3,5" });

  await form.getByRole("button", { name: "Off" }).click();
  await form.getByRole("button", { name: "Cancel" }).click();
  await expect(expression).toHaveValue("20 7 * * 3,5");
  await expression.clear();
  await automatic.uncheck();
  await save.click();
  await expect(save).toHaveCount(0);
  expect(saved).toEqual({ automatic: false, timer: null });
});

test("a provider can set an automatic interval without a stream", async ({ page }) => {
  await mockApi(page, {
    "GET /connections": [connection({ libraries: [library(), library({ id: "other" })] })],
    "GET /libraries/other/profile": { scanIntervalSeconds: 43200, follow: null, callbacks: false },
    "GET /libraries/*/profile": apiError(503, "provider_unavailable", "Offline"),
  });
  await openConnection(page, "Settings and account");
  const form = page.getByRole("form", { name: "Check for changes" });
  await expect(form.getByText("Full scan every 12 hours.")).toBeVisible();
  await expect(form.getByRole("checkbox", { name: "Automatic scanning" })).toBeChecked();
  await expect(form.getByRole("textbox", { name: "Cron expression (UTC)" })).toHaveValue("");
  await expect(form.getByRole("button", { name: "Save checks" })).toHaveCount(0);
});

test("connection settings show the callback URL of a library that supports callbacks", async ({ page }) => {
  const path = "/callbacks/v1/12e6fdce-af39-4d41-ac43-0392681ade0c";
  await mockApi(page, {
    "GET /connections": [connection()],
    "GET /connections/*/callback-endpoint": { path },
    "GET /libraries/*/profile": { callbacks: true },
  });
  await openConnection(page, "Settings and account");
  await expect(page.getByRole("textbox", { name: "Provider callback URL" })).toHaveValue(
    new URL(path, page.url()).href,
  );
});
