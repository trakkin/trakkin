import {
  adapterField,
  authenticationId,
  completedSignIn,
  deletionImpact,
  inspection,
  promptedSignIn,
  savedConfiguration,
  signIn,
  signInMethod,
} from "#tests/e2e/connections/fixtures.ts";
import { apiError, mockApi } from "#tests/support/api.ts";
import { expect, test, type Page } from "#tests/support/app.ts";
import { connection, connectionId, discovery, library, openConnection } from "#tests/support/connections.ts";

const unconnected = {
  "GET /connections": [connection({ sources: [] })],
  "GET /connections/*/inspection": inspection({ authenticationMethods: [signInMethod] }),
};
const code = adapterField("verification_code", "Verification code");

async function connect(page: Page) {
  await page.getByLabel("Account name").fill("Alex");
  await page.getByRole("button", { name: "Connect", exact: true }).click();
}

test("signing in discovers the account's libraries even if its settings can't be read", async ({ page }) => {
  let discovered = false;
  let failed = false;
  await mockApi(page, {
    "GET /connections": () => [connection({ sources: discovered ? [library()] : [] })],
    "GET /connections/*/inspection": () => {
      if (discovered && !failed) {
        failed = true;
        return apiError(503, "provider_unavailable", "The provider did not respond in time. Try again.");
      }
      return unconnected["GET /connections/*/inspection"];
    },
    "GET /connections/*/sources": [library()],
    "POST /connections/*/authentications": promptedSignIn(code),
    "POST /connections/*/authentications/*/continuation": completedSignIn(),
    "POST /connections/*/discovery": () => {
      discovered = true;
      return discovery();
    },
  });
  await openConnection(page);
  const account = page.getByLabel("Account name");
  await page.getByRole("button", { name: "Connect", exact: true }).click();
  await expect(account).toHaveAttribute("aria-invalid", "true");
  await connect(page);
  await page.getByLabel("Verification code").fill("123456");
  await page.getByRole("button", { name: "Continue" }).click();
  await expect(page.getByText("Connected as Alex")).toBeVisible();
  const retry = page.getByRole("alert").getByRole("button", { name: "Retry" });
  await expect(page.getByRole("alert")).toContainText("The provider did not respond in time.");
  await page.getByRole("tab", { name: /^Libraries/ }).click();
  await expect(page.getByText("Fixture Catalog")).toBeVisible();
  await expect(page.getByRole("alert")).toHaveCount(0);
  await page.getByRole("tab", { name: "Settings and account" }).click();
  await retry.click();
  await expect(retry).toBeHidden();
  await expect(page.getByText("Connected as Alex")).toBeVisible();
});

test("a changed configuration asks for a new sign-in, but a failed save doesn't", async ({ page }) => {
  let saves = 0;
  await mockApi(page, {
    ...unconnected,
    "GET /connections/*/inspection": () => ({
      ...savedConfiguration(saves > 2 ? "v2" : "v1"),
      authenticationMethods: [signInMethod],
    }),
    "PUT /connections/*/configuration": () =>
      ++saves === 2 ? apiError(503, "configuration_failed", "Configuration could not be saved") : connection(),
    "POST /connections/*/authentications": promptedSignIn(code),
    "POST /connections/*/authentications/*/continuation": completedSignIn(),
    "POST /connections/*/discovery": discovery(),
  });
  await openConnection(page);
  const connected = page.getByText("Connected as Alex");
  const save = page.getByRole("button", { name: "Save configuration", exact: true });
  await connect(page);
  await page.getByLabel("Verification code").fill("123456");
  await page.getByRole("button", { name: "Continue", exact: true }).click();
  await expect(connected).toBeVisible();
  await page.getByLabel("Catalog revision").click();
  await page.getByRole("option", { name: "Revision v2", exact: true }).click();
  await save.click();
  await expect(page.getByRole("alert")).toContainText("Configuration could not be saved");
  await expect(connected).toBeVisible();
  await save.click();
  await expect(connected).toHaveCount(0);
  await connect(page);
  await expect(page.getByLabel("Verification code")).toHaveValue("");
});

test("required configuration is completed and saved before a sign-in starts", async ({ page }) => {
  const writes: unknown[] = [];
  await mockApi(page, {
    "GET /connections": [connection({ sources: [] })],
    "GET /connections/*/inspection": inspection({
      fields: [adapterField("service_url", "Service URL")],
      authenticationMethods: [{ ...signInMethod, fields: [] }],
    }),
    "PUT /connections/*/configuration": ({ body }) => {
      writes.push(body);
      return connection();
    },
    "POST /connections/*/authentications": ({ body }) => {
      writes.push(body);
      return promptedSignIn(code);
    },
  });
  await openConnection(page);
  const address = page.getByLabel("Service URL");
  const submit = page.getByRole("button", { name: "Connect", exact: true });
  await submit.click();
  await expect(address).toHaveAttribute("aria-invalid", "true");
  expect(writes).toEqual([]);
  await address.fill("http://localhost:8096");
  await submit.click();
  await expect(page.getByLabel("Verification code")).toBeVisible();
  expect(writes).toEqual([
    {
      settings: [{ key: "service_url", value: { kind: "text", value: "http://localhost:8096" } }],
      secretPatches: [],
    },
    { method: signInMethod.key, values: [] },
  ]);
});

test("each connection keeps its own sign-in draft while it is collapsed", async ({ page }) => {
  await mockApi(page, {
    ...unconnected,
    "GET /connections": [
      connection({ sources: [] }),
      connection({ id: "second", displayName: "Second account", sources: [] }),
    ],
    [`POST /connections/${connectionId}/authentications`]: promptedSignIn(code),
  });
  await openConnection(page);
  await connect(page);
  await page.getByLabel("Verification code").fill("123456");
  const expand = (name: string) => page.getByRole("button", { name: `Expand ${name}` }).first();
  await expand("Second account").click();
  const account = page.getByRole("textbox", { name: "Account name" });
  await expect(account).toHaveValue("");
  await account.fill("Other draft");
  await expand("Fixture account").click();
  await expect(page.getByRole("textbox", { name: "Verification code" })).toHaveValue("123456");
  await expand("Second account").click();
  await expect(account).toHaveValue("Other draft");
});

test("an unsupported sign-in response leaves a way back", async ({ page }) => {
  await mockApi(page, {
    ...unconnected,
    "POST /connections/*/authentications": { ...signIn(), status: "unsupported" },
  });
  await openConnection(page);
  await connect(page);
  await expect(page.getByText(/can't complete the provider's sign-in request/)).toBeVisible();
  await page.getByRole("button", { name: "Back to sign-in" }).click();
  await expect(page.getByLabel("Account name")).toHaveValue("");
});

test("a collapsed sign-in keeps polling until its connection is forgotten", async ({ page }) => {
  await page.clock.install();
  const released = Promise.withResolvers<void>();
  let polls = 0;
  await mockApi(page, {
    ...unconnected,
    "POST /connections/*/authentications": signIn(),
    "POST /connections/*/authentications/*/continuation": async () => {
      polls += 1;
      await released.promise;
      return signIn();
    },
    "GET /connections/*/deletion-impact": deletionImpact,
    "POST /connections/*/deletion": deletionImpact,
  });
  await openConnection(page);
  await connect(page);
  const message = page.getByText("Complete authentication with the provider.");
  await expect(message).toBeVisible();
  await page.getByRole("button", { name: "Collapse Fixture account" }).first().click();
  const aborted = page.waitForEvent("requestfailed", (request) => request.url().endsWith("/continuation"));
  await page.clock.runFor(1_000);
  await expect.poll(() => polls).toBe(1);
  await page.getByRole("button", { name: "Expand Fixture account" }).first().click();
  await expect(message).toBeVisible();
  await page.getByRole("button", { name: "Actions for Fixture account" }).click();
  await page.getByRole("menuitem", { name: "Disconnect" }).click();
  await page.getByRole("checkbox", { name: /Forget this connection/ }).check();
  await page.getByRole("button", { name: "Forget connection" }).click();
  await aborted;
  released.resolve();
  await page.clock.runFor(3_000);
  expect(polls).toBe(1);
  await expect(page.getByRole("alert")).toHaveCount(0);
});

test("a waiting sign-in resumes polling after a failed poll or cancellation", async ({ page }) => {
  const polling = Promise.withResolvers<void>();
  const released = Promise.withResolvers<void>();
  let polls = 0;
  await mockApi(page, {
    ...unconnected,
    "POST /connections/*/authentications": signIn(),
    "POST /connections/*/authentications/*/continuation": async () => {
      polls += 1;
      if (polls === 1) return apiError(503, "retry", "Continuation temporarily failed");
      if (polls > 2) return signIn({ status: "cancelled", prompt: null });
      polling.resolve();
      await released.promise;
      return signIn();
    },
    "POST /connections/*/authentications/*/cancellation": apiError(503, "retry", "Cancellation temporarily failed"),
  });
  await openConnection(page);
  await connect(page);
  await expect(page.getByRole("alert")).toContainText("Continuation temporarily failed");
  await polling.promise;
  await page.getByRole("button", { name: "Cancel", exact: true }).click();
  released.resolve();
  await expect(page.getByRole("alert")).toContainText("Cancellation temporarily failed");
  await expect(page.getByText("Authentication cancelled.")).toBeVisible();
  expect(polls).toBe(3);
});

test("an unavailable sign-in stops polling and can be started again", async ({ page }) => {
  await page.clock.install();
  const polls: string[] = [];
  let starts = 0;
  await mockApi(page, {
    ...unconnected,
    "POST /connections/*/authentications": () => signIn(++starts === 1 ? {} : { id: "replacement" }),
    "POST /connections/*/authentications/*/continuation": ({ params }) => {
      polls.push(params[1]);
      if (params[1] === authenticationId)
        return apiError(409, "authentication_session_unavailable", "Authentication process unavailable");
      return signIn({ id: "replacement", status: "cancelled", prompt: null });
    },
  });
  await openConnection(page);
  await connect(page);
  await expect(page.getByText("Complete authentication with the provider.")).toBeVisible();
  await page.clock.runFor(1_000);
  await expect(page.getByRole("alert")).toContainText("Select Connect to start again.");
  await page.clock.runFor(3_000);
  expect(polls).toEqual([authenticationId]);
  await connect(page);
  await expect(page.getByText("Complete authentication with the provider.")).toBeVisible();
  await page.clock.runFor(1_000);
  await expect(page.getByText("Authentication cancelled.")).toBeVisible();
  expect(polls).toEqual([authenticationId, "replacement"]);
});

test("approval, a profile choice and a secret finish before libraries are discovered", async ({ page }) => {
  const answers: unknown[] = [];
  let discoveries = 0;
  const profile = adapterField("profile", "Profile", {
    optionsOnly: true,
    options: ["Owner", "Alex"].map((name) => ({ displayName: name, value: { kind: "text", value: name } })),
  });
  const pin = adapterField("pin", "Profile PIN", { secret: true });
  const steps = [promptedSignIn(profile), promptedSignIn(pin), completedSignIn()];
  await mockApi(page, {
    ...unconnected,
    "POST /connections/*/authentications": signIn(),
    "POST /connections/*/authentications/*/continuation": ({ body }) => {
      answers.push(body.values);
      return steps[answers.length - 1];
    },
    "POST /connections/*/discovery": () => {
      discoveries += 1;
      return discovery();
    },
  });
  await openConnection(page);
  await connect(page);
  await page.getByRole("combobox", { name: "Profile" }).click();
  await page.getByRole("option", { name: "Alex" }).click();
  const submit = page.getByRole("button", { name: "Continue", exact: true });
  await submit.click();
  await expect(page.getByLabel("Profile PIN")).toHaveAttribute("type", "password");
  await page.getByLabel("Profile PIN").fill("0123");
  expect(discoveries).toBe(0);
  await submit.click();
  await expect(page.getByText("Connected as Alex")).toBeVisible();
  await expect.poll(() => discoveries).toBe(1);
  expect(answers).toEqual([
    [],
    [{ key: "profile", value: { kind: "text", value: "Alex" } }],
    [{ key: "pin", value: { kind: "text", value: "0123" } }],
  ]);
  await page.getByRole("button", { name: "Sign in again" }).click();
  await expect(page.getByRole("button", { name: "Connect", exact: true })).toBeVisible();
});
