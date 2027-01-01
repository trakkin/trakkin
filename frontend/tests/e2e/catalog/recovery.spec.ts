import { mockApi } from "#tests/support/api.ts";
import { expect, test } from "#tests/support/app.ts";
import { catalogEntry, catalogPage, libraryPage } from "#tests/support/catalog.ts";
import { connection, library, libraryId } from "#tests/support/connections.ts";
import { runDetail } from "#tests/support/synchronization.ts";

const restore = runDetail({ run: { name: "Restore library", status: "completed", trigger: "recovery" } });
const { item } = catalogEntry("Northstar", "movie/1");
const version = {
  revision: 7,
  retired: false,
  observedAt: 10,
  providerVersion: "1.0",
  item: {
    ...item,
    state: {
      tracked: true,
      fields: [
        { field: { kind: "note" }, value: { kind: "text", value: "Keep current note" } },
        { field: { kind: "rating" }, value: { kind: "rating", value: "8" } },
      ],
    },
  },
};

test("a library can be restored from a complete scan, but not from a partial one", async ({ page }) => {
  await mockApi(page, {
    "GET /connections": [connection()],
    "GET /libraries/*/items": catalogPage([catalogEntry("Northstar", "movie/1")]),
    "GET /libraries/*/checkpoints": {
      checkpoints: [
        { id: "new", capturedAt: 23, complete: false, revision: 7, providerVersion: "2.0" },
        { id: "old", capturedAt: 12, complete: true, revision: 2, providerVersion: "1.0", scanId: "scan" },
      ],
      nextCursor: null,
    },
    "POST /sync/recoveries": ({ body }) => {
      expect(body).toEqual({
        target: { kind: "library", libraryId, checkpoint: "old" },
        protection: "until_sources_change",
        includeRemovals: false,
      });
      return restore;
    },
    "GET /sync/runs/*": restore,
  });
  await page.goto(libraryPage);
  await page.getByRole("button", { name: "Recovery", exact: true }).click();
  await expect(page.getByRole("button", { name: /Partial/ })).toBeDisabled();
  await page.getByRole("button", { name: /Revision 2/ }).click();
  await page.getByRole("button", { name: "Preview library restore" }).click();
  await expect(page.getByRole("dialog", { name: "Restore library" })).toBeVisible();
});

test("a removed entry is unlocked first and restores only the chosen fields", async ({ page }) => {
  await mockApi(page, {
    "GET /connections": [connection()],
    "GET /libraries/*/items": catalogPage([]),
    "GET /libraries/*/checkpoints": { checkpoints: [], nextCursor: null },
    "GET /libraries/*/versions": { versions: [{ ...version, validUntil: 8 }], nextCursor: null },
    "GET /libraries/*/items/*/locks": [{ value: { field: { kind: "tracking" } } }],
    "DELETE /libraries/*/items/*/locks": ({ body }) => {
      expect(body).toEqual({ kind: "tracking" });
    },
    "POST /sync/recoveries": ({ body }) => {
      expect(body.target).toEqual({
        kind: "item",
        libraryId,
        key: "movie/1",
        revision: 7,
        fields: [{ kind: "rating" }],
      });
      return restore;
    },
    "GET /sync/runs/*": restore,
  });
  await page.goto(libraryPage);
  await page.getByRole("button", { name: "Recovery", exact: true }).click();
  await page.getByRole("tab", { name: "Removed entries" }).click();
  await page.getByRole("button", { name: "Northstar" }).click();
  await page.getByRole("button", { name: /Revision 7/ }).click();
  const preview = page.getByRole("button", { name: "Preview item restore" });
  const rating = page.getByRole("checkbox", { name: /Rating/ });
  await expect(preview).toBeDisabled();
  await page.getByRole("button", { name: "Unlock entry" }).click();
  await expect(preview).toBeEnabled();
  await page.getByRole("checkbox", { name: /Keep current note/ }).click();
  await rating.click();
  await expect(preview).toBeDisabled();
  await rating.click();
  await preview.click();
  await expect(page).toHaveURL(/synchronization\?run=/);
});

test("a removed library keeps its saved entries readable", async ({ page }) => {
  await mockApi(page, {
    "GET /connections": [connection({ libraries: [library({ availability: "removed" })] })],
    "GET /libraries/*/checkpoints": { checkpoints: [], nextCursor: null },
    "GET /libraries/*/versions": { versions: [version], nextCursor: null },
  });
  await page.goto("/catalog");
  await page.getByText("History for unavailable or unselected libraries").click();
  await page.getByRole("button", { name: "Recovery", exact: true }).click();
  await page.getByRole("tab", { name: "Saved entries" }).click();
  await page.getByRole("button", { name: "Northstar" }).click();
  await page.getByRole("button", { name: /Revision 7/ }).click();
  await expect(page.getByRole("checkbox", { name: /Rating/ })).toBeVisible();
  await expect(page.getByRole("button", { name: "Preview item restore" })).toBeDisabled();
});
