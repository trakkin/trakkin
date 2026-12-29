import type { Policy, Profile } from "#/lib/api/generated/client.ts";
import {
  archiveLibrary,
  backupLibrary,
  destination,
  mainLibrary,
  policy,
  secondSource,
  trackingLibrary,
} from "#tests/e2e/synchronization/fixtures.ts";
import { apiError, connection, fallback, json, mockApi, source, sourceId } from "#tests/support/api.ts";
import { expect, expectNoHorizontalOverflow, test } from "#tests/support/app.ts";

test("policy deletion confirms, keeps errors in context and restores keyboard focus", async ({ page }) => {
  let attempts = 0;
  const deletion = Promise.withResolvers<void>();
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/connections") return json(route, []);
    if (path === "/api/v1/sync/policies") return json(route, attempts < 2 ? [policy] : []);
    if (path === `/api/v1/sync/policies/${policy.id}` && route.request().method() === "DELETE") {
      if (++attempts === 1) return apiError(route, 409, "conflict", "Another run is in progress");
      await deletion.promise;
      return route.fulfill({ status: 204 });
    }
    return fallback(route);
  });
  await page.goto("/synchronization");
  const trigger = page
    .getByRole("region", { name: "Synchronization policies" })
    .getByRole("button", { name: "Delete policy" });
  await trigger.click();
  const dialog = page.getByRole("alertdialog", { name: "Delete policy?" });
  await expect(dialog).toContainText(policy.draft.name);
  const cancel = dialog.getByRole("button", { name: "Cancel" });
  await cancel.click();
  await expect(trigger).toBeFocused();
  expect(attempts).toBe(0);
  await trigger.press("Enter");
  const confirm = dialog.getByRole("button", { name: "Delete policy" });
  await confirm.click();
  await expect(dialog.getByRole("alert")).toHaveText("Another run is in progress");
  await confirm.click();
  await expect(cancel).toBeDisabled();
  await expect(confirm).toHaveAttribute("aria-busy", "true");
  deletion.resolve();
  await expect(dialog).toBeHidden();
  await expect(page.getByRole("heading", { name: "No policies yet" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Create policy" })).toBeFocused();
});

test("configures a route first and limits data and resolvers to that route's capabilities", async ({ page }) => {
  let saved: unknown;
  const completionProfile: Profile = {
    capabilityProfiles: [
      {
        id: "playable",
        appendHistory: true,
        removable: false,
        creatable: false,
        fields: [{ field: { kind: "completed" }, writable: true, clearable: false }],
      },
    ],
    listEvents: true,
    writeEvents: true,
    firstWatchOnly: false,
    watch: false,
    callbacks: false,
    maximumWrites: 5,
    lookupNamespaces: [],
  };
  const countProfile: Profile = {
    ...completionProfile,
    writeEffects: {
      status: {
        affects: ["progress", "dates", "completions", "history"],
        description: "may record plays when an entry is completed.",
      },
    },
    capabilityProfiles: [
      {
        id: "counter",
        appendHistory: false,
        removable: false,
        creatable: true,
        fields: [
          { field: { kind: "progress", axis: "episode" }, writable: true, clearable: false },
          { field: { kind: "status" }, writable: true, clearable: false },
        ],
      },
    ],
    writeEvents: false,
  };
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/connections")
      return json(route, [
        {
          ...connection,
          sources: [
            { ...source, displayName: mainLibrary },
            { ...source, id: secondSource, displayName: backupLibrary },
            { ...source, id: destination, displayName: trackingLibrary },
          ],
        },
      ]);
    if (path === `/api/v1/sources/${sourceId}/profile` || path === `/api/v1/sources/${secondSource}/profile`)
      return json(route, completionProfile);
    if (path === `/api/v1/sources/${destination}/profile`) return json(route, countProfile);
    if (path === "/api/v1/sync/policies") {
      if (route.request().method() === "POST") {
        const draft = route.request().postDataJSON();
        if (draft.schedule.expression === "0 0 30 2 *")
          return json(
            route,
            {
              code: "invalid_field",
              message: "Check the schedule",
              fieldProblems: [{ path: "schedule.expression", code: "invalid_cron", message: "No matching date." }],
            },
            400,
          );
        saved = draft;
        return json(route, policy);
      }
      return json(route, []);
    }
    return fallback(route);
  });
  await page.goto("/synchronization");
  await page.getByRole("button", { name: "Create policy" }).click();
  const name = page.getByRole("textbox", { name: "Policy name" });
  const editor = name.locator("xpath=ancestor::form");
  const save = editor.getByRole("button", { name: "Save policy" });
  await expect(save).toBeEnabled();
  await expect(name).not.toHaveAttribute("aria-invalid", "true");
  await expect(editor.getByText("Enter a policy name.")).toHaveCount(0);
  await save.click();
  await expect(name).toBeFocused();
  await expect(name).toHaveAccessibleDescription("Enter a policy name.");
  expect(saved).toBeUndefined();
  await name.fill("Sync progress");
  await expect(name).not.toHaveAttribute("aria-invalid", "true");
  await expect(editor.getByRole("heading", { level: 2 })).toHaveText(["When to run", "Route", "Data"]);
  await expect(editor.getByRole("tablist")).toHaveCount(0);
  await expect(page.getByRole("region", { name: "Data" })).toContainText(
    "Choose a source and a destination to see available data.",
  );
  const readFrom = page.getByRole("region", { name: "Read from" });
  const writeTo = page.getByRole("region", { name: "Write to" });
  await expect(readFrom).toHaveAccessibleDescription("Choose a source.");
  await expect(writeTo).toHaveAccessibleDescription("Choose a destination.");
  await readFrom.getByRole("checkbox", { name: new RegExp(mainLibrary) }).click();
  await writeTo.getByRole("checkbox", { name: new RegExp(trackingLibrary) }).click();
  const conflictingChoice = writeTo.getByRole("checkbox", { name: new RegExp(mainLibrary) });
  await expect(conflictingChoice).toBeDisabled();
  await expect(conflictingChoice).toHaveAccessibleDescription("Selected in Read from");
  const create = writeTo.getByRole("checkbox", { name: "Create missing entries" });
  await expect(create).toBeEnabled();
  await expect(create).not.toBeChecked();
  await create.click();
  await expect(create).toBeChecked();
  await create.click();
  const runSettings = page.getByRole("region", { name: "When to run" });
  const runOptions = runSettings.getByRole("group", { name: "Run options" });
  const cronCard = runSettings.getByRole("group", { name: "Cron timer" });
  const review = runOptions.getByRole("checkbox", { name: "Review changes before applying" });
  await expect(review).toBeChecked();
  await review.click();
  const expression = cronCard.getByRole("textbox", { name: "Cron expression (UTC)" });
  await expect(expression).toHaveValue("");
  await expect(expression).toHaveAccessibleDescription("No timer");
  const fields = runSettings.getByRole("group", { name: "Cron fields" });
  await expect(fields.getByRole("button")).toHaveText(["Minute", "Hour", "Day", "Month", "Weekday"]);
  await fields.getByRole("button", { name: "Weekday", exact: true }).click();
  await page.getByRole("dialog", { name: "Weekday" }).getByRole("button", { name: "Wed" }).click();
  await expect(expression).toHaveValue("0 * * * 3");
  await fields.getByRole("button", { name: "Weekday", exact: true }).click();
  await page.getByRole("dialog", { name: "Weekday" }).getByRole("button", { name: "Any (*)", exact: true }).click();
  await expect(expression).toHaveValue("0 * * * *");
  await expression.fill("0 0 30 2 *");
  await save.click();
  await expect(expression).toBeFocused();
  await expect(expression).toHaveAccessibleDescription("No matching date.");
  await expression.fill("5 7 * * 3,5");
  await expect(expression).toHaveAccessibleDescription("At 07:05, on Wednesday and Friday.");
  await expect(expression).not.toHaveAttribute("aria-invalid", "true");
  await fields.getByRole("button", { name: "Minute", exact: true }).click();
  const picker = page.getByRole("dialog", { name: "Minute", exact: true });
  const minute = picker.getByRole("spinbutton", { name: "Minute" });
  await expect(expression).toBeVisible();
  await expect(minute).toHaveValue("5");
  await minute.fill("60");
  await expect(picker.getByRole("button", { name: "Set" })).toBeDisabled();
  await minute.fill("20");
  await minute.press("Enter");
  await expect(expression).toHaveValue("20 7 * * 3,5");
  await expect(runSettings.getByText("At 07:20, on Wednesday and Friday.")).toBeVisible();
  const progress = page.getByRole("group", { name: "Progress", exact: true });
  const progressToggle = progress.getByRole("checkbox", { name: "Sync progress", exact: true });
  await expect(progressToggle).toBeChecked();
  await expect(progressToggle).toBeEnabled();
  await expect(progress.getByRole("combobox", { name: "Progress resolver" })).toHaveCount(0);
  const counting = progress.getByRole("group", { name: "Count progress with gaps" });
  await expect(counting.getByRole("radio", { name: /Stop at the first gap/ })).toBeChecked();
  const highest = counting.getByRole("radio", { name: /Use the highest number/ });
  await highest.check();
  await progressToggle.click();
  await expect(counting).toHaveCount(0);
  await expect(progress.getByRole("group", { name: "Write safeguards" })).toHaveCount(0);
  await save.click();
  await expect(page.getByRole("region", { name: "Data" })).toHaveAccessibleDescription(
    "Select at least one available data type.",
  );
  expect(saved).toBeUndefined();
  await progressToggle.click();
  await expect(highest).toBeChecked();
  const deriveStatus = progress.getByRole("checkbox", { name: "Fill in status from progress" });
  await expect(deriveStatus).not.toBeChecked();
  await deriveStatus.click();
  await expect(deriveStatus).toBeChecked();
  const effects = page
    .getByRole("alert")
    .filter({ hasText: "List status, Start and finish dates, Times completed, History" });
  await expect(effects).toBeVisible();
  const explanation = effects.getByText(/may record plays when an entry is completed/);
  await expect(explanation).toBeVisible();
  await deriveStatus.click();
  await expect(effects).toHaveCount(0);
  await expect(explanation).toHaveCount(0);
  await expect(progress.getByRole("checkbox", { name: "Fill in dates from progress" })).toHaveCount(0);
  const descriptions = [
    ["Progress", "Sync completed items or a total count, depending on what the destination tracks.", true],
    ["History", "No selected destination can accept this data.", false],
    ["List status", "No selected source can provide this data.", false],
    ["Ratings", "No source can send this data and no destination can receive it.", false],
  ] as const;
  for (const [option, text, available] of descriptions) {
    const card = page.getByRole("group", { name: option, exact: true });
    const checkbox = card.getByRole("checkbox", { name: `Sync ${option.toLowerCase()}`, exact: true });
    const description = card.getByText(text, { exact: true });
    if (!available) await expect(checkbox).toBeDisabled();
    await expect(checkbox).toHaveAccessibleDescription(text);
    await expect(description).toBeVisible();
  }
  await expect(expression).toHaveValue("20 7 * * 3,5");
  const backupChoice = readFrom.getByRole("checkbox", { name: new RegExp(backupLibrary) });
  await backupChoice.click();
  const priority = page.getByRole("list", { name: "Source order" });
  const rows = priority.getByRole("listitem");
  const backup = priority.getByRole("button", { name: `Reorder ${backupLibrary}` });
  await backup.focus();
  await page.keyboard.press("Enter");
  await page.keyboard.press("ArrowUp");
  await expect(rows.first()).toHaveAccessibleName(backupLibrary);
  await page.keyboard.press("Escape");
  await expect(rows.first()).toHaveAccessibleName(mainLibrary);
  await expect(backup).toBeFocused();
  await page.keyboard.press("Enter");
  await page.keyboard.press("ArrowUp");
  await page.keyboard.press("Enter");
  await expect(rows.first()).toHaveAccessibleName(backupLibrary);
  await expect(backup).toBeFocused();
  expect(saved).toBeUndefined();
  await expect(deriveStatus).not.toBeChecked();
  await expectNoHorizontalOverflow(page);
  const resolver = progress.getByRole("combobox", { name: "Progress resolver" });
  await expect(resolver).toBeEnabled();
  await resolver.click();
  await page.getByRole("option", { name: /Follow source order/ }).click();
  await page.setViewportSize({ ...page.viewportSize()!, height: 550 });
  await name.hover();
  await expect(save).toBeInViewport({ ratio: 1 });
  await resolver.scrollIntoViewIfNeeded();
  await expect(name).not.toBeInViewport();
  await expect(save).toBeInViewport({ ratio: 1 });
  await expect(page.getByRole("heading", { name: "Create policy", exact: true })).toBeInViewport();
  await save.click();
  await expect
    .poll(() => saved)
    .toMatchObject({
      name: "Sync progress",
      review: false,
      schedule: { kind: "cron", expression: "20 7 * * 3,5" },
      request: {
        rules: { deriveStatus: false, createEntries: false },
        sources: [secondSource, sourceId],
        destinations: [destination],
        progressCounting: "highest",
        selections: [{ data: "progress", resolver: "precedence" }],
      },
    });
});

test("disabling a timer preserves its expression and clearing it saves a manual policy", async ({ page, isMobile }) => {
  const timed: Policy = { ...policy, draft: { ...policy.draft, schedule: { kind: "cron", expression: "5 4 * * *" } } };
  let saved: unknown;
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/connections")
      return json(route, [
        { ...connection, sources: [source, { ...source, id: destination, displayName: trackingLibrary }] },
      ]);
    if (path.endsWith("/profile"))
      return json(route, {
        capabilityProfiles: [
          {
            id: "playable",
            appendHistory: false,
            removable: false,
            creatable: false,
            fields: [{ field: { kind: "completed" }, writable: true, clearable: false }],
          },
        ],
        listEvents: false,
        writeEvents: false,
        firstWatchOnly: false,
        watch: false,
        callbacks: false,
        maximumWrites: 5,
        lookupNamespaces: [],
      });
    if (path === `/api/v1/sync/policies/${policy.id}` && route.request().method() === "PUT") {
      saved = route.request().postDataJSON();
      return json(route, policy);
    }
    if (path === "/api/v1/sync/policies") return json(route, [timed]);
    return fallback(route);
  });
  await page.goto("/synchronization");
  await page.getByRole("button", { name: "Edit policy" }).click();
  const settings = page.getByRole("region", { name: "When to run" });
  const runOptions = settings.getByRole("group", { name: "Run options" });
  const cronCard = settings.getByRole("group", { name: "Cron timer" });
  const automatic = runOptions.getByRole("checkbox", { name: "Enable automatic runs" });
  const expression = cronCard.getByRole("textbox", { name: "Cron expression (UTC)" });
  await expect(expression).toHaveValue("5 4 * * *");
  await expect(settings.locator("time")).toBeVisible();
  if (!isMobile) {
    await page.setViewportSize({ width: 600, height: 900 });
  }
  await expectNoHorizontalOverflow(page);
  await automatic.uncheck();
  await expect(settings.locator("time")).toHaveCount(0);
  await expect(expression).toHaveValue("5 4 * * *");
  await automatic.check();
  await expect(settings.locator("time")).toBeVisible();
  await expression.clear();
  await expect(expression).toHaveAccessibleDescription("No timer");
  await expect(settings.locator("time")).toHaveCount(0);
  await expect(page.getByRole("checkbox", { name: "Sync progress" })).toBeEnabled();
  await page.getByRole("button", { name: "Save policy" }).click();
  await expect.poll(() => saved).toMatchObject({ policy: { schedule: { kind: "manual" } } });
});

test("can drag an unchecked library without losing the saved priority of other sources", async ({ page, isMobile }) => {
  const archiveSource = "aaaaaaaa-1111-4444-8888-000000000002";
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/connections")
      return json(route, [
        {
          ...connection,
          sources: [
            { ...source, displayName: mainLibrary },
            { ...source, id: secondSource, displayName: backupLibrary },
            { ...source, id: archiveSource, displayName: archiveLibrary },
            { ...source, id: destination, displayName: trackingLibrary },
          ],
        },
      ]);
    if (path === "/api/v1/sync/policies")
      return json(route, [
        {
          ...policy,
          draft: { ...policy.draft, request: { ...policy.draft.request, sources: [archiveSource, sourceId] } },
        },
      ]);
    return fallback(route);
  });
  await page.goto("/synchronization");
  await page.getByRole("button", { name: "Edit policy" }).click();
  const priority = page.getByRole("list", { name: "Source order" });
  const handle = priority.getByRole("button", { name: `Reorder ${backupLibrary}` });
  const backup = priority.getByRole("checkbox", { name: new RegExp(backupLibrary) });
  const rows = priority.getByRole("listitem");
  await expect(rows.first()).toHaveAccessibleName(archiveLibrary);
  await expect(rows.nth(1)).toHaveAccessibleName(backupLibrary);
  await expect(rows.nth(2)).toHaveAccessibleName(mainLibrary);
  await expect(backup).not.toBeChecked();
  await handle.scrollIntoViewIfNeeded();
  const origin = (await handle.boundingBox())!;
  const target = (await rows.first().boundingBox())!;
  const x = origin.x + origin.width / 2;
  const y = origin.y + origin.height / 2;
  const targetY = target.y + target.height / 2;
  const touch = isMobile ? await page.context().newCDPSession(page) : undefined;
  if (touch) {
    await touch.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x, y }] });
    await expect(priority.getByRole("checkbox").first()).toBeDisabled();
    await touch.send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [{ x, y: targetY }] });
  } else {
    await page.mouse.move(x, y);
    await page.mouse.down();
    await page.mouse.move(x, y - 10, { steps: 4 });
    await page.mouse.move(x, targetY, { steps: 20 });
  }
  await expect(priority.locator(":scope > li").first()).toContainText(backupLibrary);
  if (touch) {
    await touch.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
    await touch.detach();
  } else {
    await page.mouse.up();
  }
  await expect(rows.first()).toHaveAccessibleName(backupLibrary);
  await expect(handle).toBeFocused();
  await expect(backup).not.toBeChecked();
  await page.getByRole("region", { name: "Data" }).scrollIntoViewIfNeeded();
  await priority.scrollIntoViewIfNeeded();
  await expect(rows.first()).toHaveAccessibleName(backupLibrary);
  await backup.click();
  await expect(rows.nth(1)).toHaveAccessibleName(archiveLibrary);
  await expect(rows.nth(2)).toHaveAccessibleName(mainLibrary);
});

test("a list-only policy mirrors removals only when explicitly selected", async ({ page }) => {
  let saved: unknown;
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/connections")
      return json(route, [
        { ...connection, sources: [source, { ...source, id: destination, displayName: trackingLibrary }] },
      ]);
    if (path.endsWith("/profile")) {
      const writable = path.includes(destination);
      return json(route, {
        capabilityProfiles: [
          {
            id: "entry",
            appendHistory: false,
            removable: false,
            creatable: false,
            fields: [
              {
                field: { kind: "membership", list: writable ? "custom:Weekend" : "planned" },
                writable,
                clearable: false,
                list: { label: writable ? "Weekend" : "Planned", removable: writable, autoConsumed: writable },
              },
            ],
          },
        ],
        listEvents: false,
        writeEvents: false,
        firstWatchOnly: false,
        watch: false,
        callbacks: false,
        maximumWrites: 5,
        lookupNamespaces: [],
      } satisfies Profile);
    }
    if (path === `/api/v1/sync/policies/${policy.id}` && route.request().method() === "PUT") {
      saved = route.request().postDataJSON();
      return json(route, policy);
    }
    if (path === "/api/v1/sync/policies") return json(route, [policy]);
    return fallback(route);
  });
  await page.goto("/synchronization");
  await page.getByRole("button", { name: "Edit policy" }).click();
  const lists = page.getByRole("group", { name: "List membership" });
  await lists.getByLabel("Source list").click();
  await page.getByRole("option", { name: /Planned/ }).click();
  await lists.getByLabel("Destination list").click();
  await page.getByRole("option", { name: /Weekend/ }).click();
  await lists.getByRole("button", { name: "Connect lists" }).click();
  const mirror = lists.getByRole("checkbox", { name: /Mirror this list/ });
  await expect(mirror).not.toBeChecked();
  await mirror.check();
  const review = page.getByRole("checkbox", { name: "Review changes before applying" });
  await expect(lists.getByRole("alert")).toHaveCount(0);
  await review.uncheck();
  await expect(lists.getByRole("alert")).toBeVisible();
  await review.check();
  await expect(lists.getByRole("alert")).toHaveCount(0);
  await expectNoHorizontalOverflow(page);
  await page.getByRole("button", { name: "Save policy" }).click();
  await expect
    .poll(() => saved)
    .toMatchObject({
      policy: {
        request: {
          selections: [],
          memberships: [
            { source: sourceId, sourceList: "planned", destination, destinationList: "custom:Weekend", mirror: true },
          ],
        },
      },
    });
});

test("a policy copy starts on demand and saves as a new policy with its own timer", async ({ page }) => {
  let saved: unknown;
  await mockApi(page, async (route) => {
    const request = route.request();
    const path = new URL(request.url()).pathname;
    if (path === "/api/v1/connections")
      return json(route, [
        { ...connection, sources: [source, { ...source, id: destination, displayName: trackingLibrary }] },
      ]);
    if (path === "/api/v1/sync/policies") {
      if (request.method() === "GET") return json(route, [policy]);
      saved = request.postDataJSON();
      return json(route, policy);
    }
    if (path.endsWith("/profile"))
      return json(route, {
        capabilityProfiles: [{ fields: [{ field: { kind: "completed" }, writable: true }] }],
        maximumWrites: 5,
      });
    return fallback(route);
  });
  await page.goto("/synchronization");
  await page.getByRole("button", { name: "Duplicate policy" }).click();
  await expect(page.getByRole("textbox", { name: "Policy name" })).toHaveValue(`Copy of ${policy.draft.name}`);
  await expect(page.getByRole("checkbox", { name: "Enable automatic runs" })).not.toBeChecked();
  const save = page.getByRole("button", { name: "Save policy" });
  await expect(save).toBeInViewport({ ratio: 1 });
  const presets = page.getByRole("group", { name: "Timer presets" });
  const expression = page.getByRole("textbox", { name: "Cron expression (UTC)" });
  await presets.getByRole("button", { name: "Hourly" }).click();
  await expect(expression).toHaveValue("0 * * * *");
  await presets.getByRole("button", { name: "Off" }).click();
  await expect(expression).toHaveValue("");
  await presets.getByRole("button", { name: "Daily" }).click();
  await expect(expression).toHaveValue("0 0 * * *");
  await save.click();
  await expect
    .poll(() => saved)
    .toMatchObject({
      enabled: false,
      review: true,
      schedule: { kind: "cron", expression: "0 0 * * *" },
      request: { sources: [sourceId], destinations: [destination] },
    });
});

test("unsaved policy changes survive a cancelled exit and follow the confirmed destination", async ({ page }) => {
  await mockApi(page, fallback);
  await page.goto("/synchronization");
  const create = page.getByRole("button", { name: "Create policy" });
  await create.click();
  const back = page.getByRole("button", { name: "Back to policies" });
  await back.click();
  await create.click();
  const name = page.getByRole("textbox", { name: "Policy name" });
  await name.fill("New route");
  await back.click();
  const dialog = page.getByRole("alertdialog", { name: "Discard policy changes?" });
  await dialog.getByRole("button", { name: "Cancel" }).click();
  await expect(name).toHaveValue("New route");
  await page.getByRole("link", { name: "Manage connections" }).click();
  await dialog.getByRole("button", { name: "Discard changes" }).click();
  await expect(page).toHaveURL(/\/integrations\/connections$/);
});
