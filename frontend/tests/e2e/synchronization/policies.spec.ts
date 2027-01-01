import type { Policy } from "#/lib/api/generated/client.ts";
import { apiError, mockApi } from "#tests/support/api.ts";
import { expect, test } from "#tests/support/app.ts";
import { connection, library, libraryId, profile } from "#tests/support/connections.ts";
import { destinationId, policy, policyId } from "#tests/support/synchronization.ts";

const completed = profile([{ field: { kind: "completed" }, writable: true, clearable: false }]);
const main = library({ displayName: "Main library" });
const backup = library({ id: "backup", displayName: "Backup library" });
const archive = library({ id: "archive", displayName: "Archive library" });
const tracking = library({ id: destinationId, displayName: "Tracking library" });

function policyReading(...sources: string[]): Policy {
  const { draft, ...saved } = policy();
  return { ...saved, draft: { ...draft, request: { ...draft.request, sources } } };
}

test("a policy deletion asks first, keeps errors in the dialog and restores focus", async ({ page }) => {
  const deleted = Promise.withResolvers<void>();
  let attempts = 0;
  await mockApi(page, {
    "GET /sync/policies": () => (attempts < 2 ? [policy()] : []),
    [`DELETE /sync/policies/${policyId}`]: async () => {
      if (++attempts === 1) return apiError(409, "conflict", "Another run is in progress");
      await deleted.promise;
    },
  });
  await page.goto("/synchronization");
  const policies = page.getByRole("region", { name: "Synchronization policies" });
  const trigger = policies.getByRole("button", { name: "Delete policy" });
  await trigger.click();
  const dialog = page.getByRole("alertdialog", { name: "Delete policy?" });
  const cancel = dialog.getByRole("button", { name: "Cancel" });
  const confirm = dialog.getByRole("button", { name: "Delete policy" });
  await expect(dialog).toContainText("Library merge");
  await cancel.click();
  await expect(trigger).toBeFocused();
  expect(attempts).toBe(0);
  await trigger.press("Enter");
  await confirm.click();
  await expect(dialog.getByRole("alert")).toHaveText("Another run is in progress");
  await confirm.click();
  await expect(cancel).toBeDisabled();
  deleted.resolve();
  await expect(dialog).toBeHidden();
  await expect(page.getByRole("button", { name: "Create policy" })).toBeFocused();
});

test("a new policy only syncs data that its route supports", async ({ page }) => {
  let saved: unknown;
  await mockApi(page, {
    "GET /connections": [connection({ sources: [main, tracking] })],
    [`GET /sources/${libraryId}/profile`]: { ...completed, listEvents: true },
    "GET /sources/*/profile": profile(
      [
        { field: { kind: "progress", axis: "episode" }, writable: true, clearable: false },
        { field: { kind: "status" }, writable: true, clearable: false },
      ],
      { writeEffects: { status: { affects: ["progress", "history"], description: "may record plays." } } },
    ),
    "POST /sync/policies": ({ body }) => {
      saved = body;
      return policy();
    },
  });
  await page.goto("/synchronization");
  await page.getByRole("button", { name: "Create policy" }).click();
  const save = page.getByRole("button", { name: "Save policy" });
  const readFrom = page.getByRole("region", { name: "Read from" });
  const writeTo = page.getByRole("region", { name: "Write to" });
  const data = page.getByRole("region", { name: "Data" });
  await save.click();
  await expect(readFrom).toBeFocused();
  await expect(readFrom).toHaveAccessibleDescription("Choose a source.");
  await expect(writeTo).toHaveAccessibleDescription("Choose a destination.");
  await readFrom.getByRole("checkbox", { name: /Main library/ }).click();
  await writeTo.getByRole("checkbox", { name: /Tracking library/ }).click();
  await expect(writeTo.getByRole("checkbox", { name: /Main library/ })).toBeDisabled();

  const progress = page.getByRole("group", { name: "Progress", exact: true });
  const enabled = progress.getByRole("checkbox", { name: "Sync progress", exact: true });
  const highest = progress.getByRole("radio", { name: /Use the highest number/ });
  await highest.check();
  await enabled.click();
  await save.click();
  await expect(data).toHaveAccessibleDescription("Select at least one available data type.");
  expect(saved).toBeUndefined();
  await enabled.click();
  await expect(highest).toBeChecked();
  const effects = page.getByRole("alert").filter({ hasText: "may record plays" });
  await expect(effects).toBeVisible();
  await progress.getByRole("checkbox", { name: "Fill in status from progress" }).click();
  await expect(effects).toHaveCount(0);
  for (const name of ["history", "list status", "ratings"])
    await expect(page.getByRole("checkbox", { name: `Sync ${name}`, exact: true })).toBeDisabled();

  await page.getByRole("checkbox", { name: "Review changes before applying" }).click();
  await save.click();
  await expect
    .poll(() => saved)
    .toMatchObject({
      review: false,
      request: {
        rules: { deriveStatus: false },
        sources: [libraryId],
        destinations: [destinationId],
        progressCounting: "highest",
        selections: [{ data: "progress" }],
      },
    });
});

test("the source order can be changed from the keyboard and decides conflicts", async ({ page }) => {
  let saved: unknown;
  await mockApi(page, {
    "GET /connections": [connection({ sources: [main, backup, tracking] })],
    "GET /sources/*/profile": completed,
    "GET /sync/policies": [policyReading(libraryId, "backup")],
    "PUT /sync/policies/*": ({ body }) => {
      saved = body;
      return policy();
    },
  });
  await page.goto("/synchronization");
  await page.getByRole("button", { name: "Edit policy" }).click();
  const priority = page.getByRole("list", { name: "Source order" });
  const first = priority.getByRole("listitem").first();
  const handle = priority.getByRole("button", { name: "Reorder Backup library" });
  await handle.press("Enter");
  await page.keyboard.press("ArrowUp");
  await expect(first).toHaveAccessibleName("Backup library");
  await page.keyboard.press("Escape");
  await expect(first).toHaveAccessibleName("Main library");
  await expect(handle).toBeFocused();
  await page.keyboard.press("Enter");
  await page.keyboard.press("ArrowUp");
  await page.keyboard.press("Enter");
  await expect(first).toHaveAccessibleName("Backup library");
  await expect(handle).toBeFocused();
  await page.getByRole("combobox", { name: "Progress resolver" }).click();
  await page.getByRole("option", { name: /Follow source order/ }).click();
  await page.getByRole("button", { name: "Save policy" }).click();
  await expect
    .poll(() => saved)
    .toMatchObject({
      revision: 2,
      policy: {
        request: { sources: ["backup", libraryId], selections: [{ data: "progress", resolver: "precedence" }] },
      },
    });
});

test(
  "a library can be dragged past others, even before it is selected",
  { tag: "@mobile" },
  async ({ page, isMobile }) => {
    await mockApi(page, {
      "GET /connections": [connection({ sources: [main, backup, archive, tracking] })],
      "GET /sync/policies": [policyReading("archive", libraryId)],
    });
    await page.goto("/synchronization");
    await page.getByRole("button", { name: "Edit policy" }).click();
    const priority = page.getByRole("list", { name: "Source order" });
    const rows = priority.getByRole("listitem");
    const order = async (...names: string[]) => {
      for (const [index, name] of names.entries()) await expect(rows.nth(index)).toHaveAccessibleName(name);
    };
    await order("Archive library", "Backup library", "Main library");
    const handle = priority.getByRole("button", { name: "Reorder Backup library" });
    const backupChoice = priority.getByRole("checkbox", { name: /Backup library/ });
    await expect(backupChoice).not.toBeChecked();
    await handle.scrollIntoViewIfNeeded();
    const origin = (await handle.boundingBox())!;
    const target = (await rows.first().boundingBox())!;
    const x = origin.x + origin.width / 2;
    const y = origin.y + origin.height / 2;
    const top = target.y + target.height / 2;
    const moved = expect(priority.locator(":scope > li").first());
    if (isMobile) {
      const touch = await page.context().newCDPSession(page);
      await touch.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x, y }] });
      await expect(priority.getByRole("checkbox").first()).toBeDisabled();
      await touch.send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [{ x, y: top }] });
      await moved.toContainText("Backup library");
      await touch.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
    } else {
      await page.mouse.move(x, y);
      await page.mouse.down();
      await page.mouse.move(x, y - 10, { steps: 4 });
      await page.mouse.move(x, top, { steps: 20 });
      await moved.toContainText("Backup library");
      await page.mouse.up();
    }
    await order("Backup library", "Archive library", "Main library");
    await expect(handle).toBeFocused();
    await expect(backupChoice).not.toBeChecked();
    await backupChoice.click();
    await order("Backup library", "Archive library", "Main library");
  },
);

test("the Save button stays in view while a long policy scrolls", { tag: "@mobile" }, async ({ page }) => {
  await page.setViewportSize({ width: page.viewportSize()!.width, height: 550 });
  await mockApi(page, {
    "GET /connections": [connection({ sources: [main, backup, archive, tracking] })],
    "GET /sync/policies": [policyReading(libraryId, "backup")],
    "GET /sources/*/profile": completed,
  });
  await page.goto("/synchronization");
  await page.getByRole("button", { name: "Edit policy" }).click();
  const save = page.getByRole("button", { name: "Save policy" });
  const name = page.getByRole("textbox", { name: "Policy name" });
  await expect(name).not.toBeInViewport();
  await expect(save).toBeInViewport({ ratio: 1 });
  await name.scrollIntoViewIfNeeded();
  await expect(save).toBeInViewport({ ratio: 1 });
  await expect(page.getByRole("heading", { name: "Edit policy", exact: true })).toBeInViewport();
});

test("an automatic policy says which connection is only checked on request", async ({ page }) => {
  const checks = { follow: true, timer: null };
  await mockApi(page, {
    "GET /connections": [
      connection({ displayName: "Home server", checks }),
      connection({ id: "followed", displayName: "Followed server", checks, sources: [backup] }),
      connection({ id: "tracker", displayName: "Tracker", checks, sources: [tracking] }),
    ],
    "GET /sources/backup/profile": { ...completed, follow: "asks for new plays every 45 seconds" },
    "GET /sources/*/profile": completed,
    "GET /sync/policies": [policyReading(libraryId, "backup")],
  });
  await page.goto("/synchronization");
  await page.getByRole("button", { name: "Edit policy" }).click();
  const hint = page.getByText("Trakkin only looks for changes in Home server when you ask.");
  await expect(hint).toBeVisible();
  await page.getByRole("checkbox", { name: "Enable automatic runs" }).uncheck();
  await expect(hint).toHaveCount(0);
});

test("a list connection removes entries only if mirroring is chosen", async ({ page }) => {
  let saved: unknown;
  const list = (key: string, label: string, writable: boolean) =>
    profile([
      {
        field: { kind: "membership", list: key },
        list: { label, removable: writable, autoConsumed: writable },
        writable,
        clearable: false,
      },
    ]);
  await mockApi(page, {
    "GET /connections": [connection({ sources: [main, tracking] })],
    [`GET /sources/${destinationId}/profile`]: list("custom:Weekend", "Weekend", true),
    "GET /sources/*/profile": list("planned", "Planned", false),
    "GET /sync/policies": [policy()],
    "PUT /sync/policies/*": ({ body }) => {
      saved = body.policy.request;
      return policy();
    },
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
  await page.getByRole("button", { name: "Save policy" }).click();
  await expect
    .poll(() => saved)
    .toMatchObject({
      selections: [],
      memberships: [
        {
          source: libraryId,
          sourceList: "planned",
          destination: destinationId,
          destinationList: "custom:Weekend",
          mirror: true,
        },
      ],
    });
});

test("a policy copy is saved as a new policy without automatic runs", async ({ page }) => {
  let saved: unknown;
  await mockApi(page, {
    "GET /connections": [connection({ sources: [main, tracking] })],
    "GET /sources/*/profile": completed,
    "GET /sync/policies": [policy()],
    "POST /sync/policies": ({ body }) => {
      saved = body;
      return policy();
    },
  });
  await page.goto("/synchronization");
  await page.getByRole("button", { name: "Duplicate policy" }).click();
  await expect(page.getByRole("textbox", { name: "Policy name" })).toHaveValue("Copy of Library merge");
  await page.getByRole("button", { name: "Save policy" }).click();
  await expect
    .poll(() => saved)
    .toMatchObject({
      enabled: false,
      review: true,
      request: { sources: [libraryId], destinations: [destinationId] },
    });
});

test("unsaved policy changes survive a cancelled exit and are discarded on request", async ({ page }) => {
  await mockApi(page);
  await page.goto("/synchronization");
  const create = page.getByRole("button", { name: "Create policy" });
  const back = page.getByRole("button", { name: "Back to policies" });
  const name = page.getByRole("textbox", { name: "Policy name" });
  const dialog = page.getByRole("alertdialog", { name: "Discard policy changes?" });
  await create.click();
  await back.click();
  await create.click();
  await name.fill("New route");
  await back.click();
  await dialog.getByRole("button", { name: "Cancel" }).click();
  await expect(name).toHaveValue("New route");
  await page.getByRole("button", { name: "Quick jump", exact: true }).click();
  await page.getByRole("combobox", { name: "Quick jump" }).fill("Runs awaiting review");
  await page.getByRole("option", { name: "Runs awaiting review" }).click();
  await expect(dialog).toBeVisible();
  await expect(page).not.toHaveURL(/status=awaiting_review/);
  await dialog.getByRole("button", { name: "Discard changes" }).click();
  await expect(page.getByRole("combobox", { name: "Filter runs by status" })).toContainText("Awaiting review");
  await expect(name).toBeHidden();
});
