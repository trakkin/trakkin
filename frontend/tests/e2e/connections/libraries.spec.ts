import { apiError, mockApi } from "#tests/support/api.ts";
import { expect, test } from "#tests/support/app.ts";
import { connection, discovery, library, libraryId, openConnection, scan } from "#tests/support/connections.ts";

test("scanning a library leaves the others available and reports a failure", async ({ page }) => {
  const finished = Promise.withResolvers<void>();
  const requests: string[] = [];
  await mockApi(page, {
    "GET /connections": [
      connection({ libraries: [library(), library({ id: "second", displayName: "Second library" })] }),
    ],
    "POST /libraries/*/scans": async ({ params }) => {
      requests.push(params[0]);
      await finished.promise;
      return scan({ status: "failed" });
    },
  });
  await openConnection(page);
  const scans = page.getByRole("button", { name: "Scan", exact: true });
  await scans.first().click();
  await expect(scans.first()).toBeDisabled();
  await expect(scans.last()).toBeEnabled();
  await page.getByRole("button", { name: "Collapse Fixture account" }).first().click();
  await page.getByRole("button", { name: "Expand Fixture account" }).first().click();
  await expect(scans.first()).toBeDisabled();
  finished.resolve();
  await expect(page.getByRole("alert")).toContainText("The scan failed.");
  await expect(scans.first()).toBeEnabled();
  expect(requests).toEqual([libraryId]);
});

test("only chosen libraries are scanned and the choice survives discovery", async ({ page }) => {
  let libraries = [
    library({ displayName: "Anime", included: false }),
    library({ id: "movies", displayName: "Movies", included: false }),
  ];
  let failing = false;
  const saves: { libraryIds: string[]; scan: boolean }[] = [];
  await mockApi(page, {
    "GET /connections": () => [connection({ libraries })],
    "GET /connections/*/libraries": () => libraries,
    "PUT /connections/*/libraries": ({ body: { libraryIds, scan } }) => {
      if (failing) return apiError(503, "selection_failed", "Library selection could not be saved");
      saves.push({ libraryIds, scan });
      libraries = libraries.map((entry) => ({ ...entry, included: libraryIds.includes(entry.id) }));
      return libraries;
    },
    "POST /connections/*/discoveries": () => {
      libraries = [...libraries, library({ id: "shows", displayName: "Television", included: false })];
      return discovery();
    },
    "GET /libraries/*/scans/latest": scan(),
  });
  await openConnection(page);
  const section = page.getByRole("region", { name: "Connection libraries" });
  const choice = (name: string) => section.getByRole("checkbox", { name: `Include ${name} (Alex)`, exact: true });
  const save = section.getByRole("button", { name: "Save selection", exact: true });
  await expect(section.getByRole("button", { name: "Scan", exact: true }).first()).toBeDisabled();
  await choice("Anime").press("Space");
  await section.getByRole("button", { name: "Save and scan" }).click();
  await expect(section.getByText("Scanned 1 library.", { exact: false })).toBeVisible();
  await section.getByRole("button", { name: "Discover", exact: true }).click();
  await expect(choice("Television")).not.toBeChecked();
  await expect(choice("Movies")).not.toBeChecked();
  await expect(choice("Anime")).toBeChecked();
  await section.getByRole("checkbox", { name: "Select all", exact: true }).click();
  failing = true;
  await save.click();
  await expect(section.getByRole("alert")).toHaveText("Library selection could not be saved");
  failing = false;
  await save.click();
  await expect(section.getByText("Selection saved", { exact: true })).toBeVisible();
  expect(saves).toEqual([
    { libraryIds: [libraryId], scan: true },
    { libraryIds: [libraryId, "movies", "shows"], scan: false },
  ]);
});

test("excluding a library asks first if it stops policies", async ({ page }) => {
  let included = true;
  await mockApi(page, {
    "GET /connections": () => [connection({ libraries: [library({ included })] })],
    "PUT /connections/*/libraries": ({ body }) => {
      expect(body.libraryIds).toEqual([]);
      if (!body.confirmSynchronizationImpact)
        return apiError(409, "library_selection_confirmation_required", "Affected policies: Anime progress.");
      included = false;
      return [library({ included })];
    },
  });
  await openConnection(page);
  const section = page.getByRole("region", { name: "Connection libraries" });
  const choice = section.getByRole("checkbox", { name: "Include Fixture Catalog (Alex)", exact: true });
  const save = section.getByRole("button", { name: "Save selection", exact: true });
  const dialog = page.getByRole("alertdialog");
  await choice.click();
  await save.click();
  await expect(dialog).toContainText("Anime progress");
  await dialog.getByRole("button", { name: "Cancel" }).click();
  await expect(save).toBeFocused();
  expect(included).toBe(true);
  await save.click();
  await dialog.getByRole("button", { name: "Save selection" }).click();
  await expect(dialog).toBeHidden();
  await expect(choice).not.toBeChecked();
  expect(included).toBe(false);
});

test("scanning all libraries names the one that couldn't be scanned", async ({ page }) => {
  await mockApi(page, {
    "GET /connections": [connection()],
    "PUT /connections/*/libraries": [library()],
    "GET /libraries/*/scans/latest": scan({ status: "failed", error: "Wait 60 seconds before the next request" }),
  });
  await openConnection(page);
  const section = page.getByRole("region", { name: "Connection libraries" });
  await section.getByRole("button", { name: "Scan all", exact: true }).click();
  await expect(section.getByRole("alert")).toContainText("Fixture Catalog: Wait 60 seconds before the next request");
});

test("a running discovery can be cancelled after the page is opened again", async ({ page }) => {
  const cancelled = Promise.withResolvers<void>();
  let polling = false;
  await mockApi(page, {
    "GET /connections": [connection({ libraries: [] })],
    "GET /connections/*/discoveries/latest": async () => {
      if (!polling) return discovery({ status: "running", terminal: false });
      await cancelled.promise;
      return discovery({ status: "cancelled" });
    },
    "POST /connections/*/discoveries/*/cancel": () => {
      cancelled.resolve();
      return discovery({ status: "cancelled" });
    },
  });
  await openConnection(page, /^Libraries/);
  const section = page.getByRole("region", { name: "Connection libraries" });
  await expect(section.getByRole("status")).toHaveText("Discovering libraries…");
  polling = true;
  await section.getByRole("button", { name: "Cancel", exact: true }).click();
  await expect(page.getByRole("alert")).toContainText("You cancelled the check for libraries.");
  await expect(section.getByRole("button", { name: "Discover", exact: true })).toBeEnabled();
});
