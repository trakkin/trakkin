import type { Finding, MappingEntry } from "#/lib/api/generated/client.ts";
import { mockApi } from "#tests/support/api.ts";
import { expect, inspector, test } from "#tests/support/app.ts";
import { catalogEntry, catalogPage, noArtwork } from "#tests/support/catalog.ts";
import { connection, library, libraryId } from "#tests/support/connections.ts";
import { fingerprint } from "#tests/support/mappings.ts";
import { destinationId, policy, policyId, runDetail, runId } from "#tests/support/synchronization.ts";

const finding: Finding = {
  id: "unmatched",
  runId,
  policyId,
  runName: "Library merge",
  createdAt: 0,
  kind: "no_destination_match",
  libraryId,
  count: 2_051,
};
const first = {
  position: 1,
  title: "First light",
  itemKey: "episode/start",
  reference: "example.library://episode/start",
};

test("findings load when they are opened and an item can be mapped from there", async ({ page }) => {
  const reads: (string | null)[] = [];
  const searches: unknown[] = [];
  const item = catalogEntry(first.title, first.itemKey);
  item.ancestors = [{ key: "show", title: "Lighthouse" }];
  const show: MappingEntry = {
    reference: "example.tracker://show/42",
    title: "Lighthouse",
    detail: "Destination library",
    artwork: noArtwork,
    link: null,
    parts: [],
    identifiers: [],
  };
  let saves = 0;
  await mockApi(page, {
    "GET /connections": [
      connection({ libraries: [library(), library({ id: destinationId }), library({ id: "other" })] }),
    ],
    "GET /sync/policies": [policy()],
    "GET /sync/findings": { groups: [finding], nextCursor: null },
    "GET /sync/findings/*/items": ({ query }) => {
      reads.push(query.get("cursor"));
      if (query.has("cursor")) return { items: [{ position: 2, title: "Second light", itemKey: "episode/next" }] };
      return { items: [first], nextCursor: 1 };
    },
    "GET /libraries/*/items": catalogPage([item]),
    "GET /libraries/*/items/*": item.item,
    "GET /mappings/entries": ({ query }) => {
      searches.push(Object.fromEntries(query));
      return [show];
    },
    "POST /mappings": ({ body }) => {
      expect(body).toEqual({
        expectedFingerprint: fingerprint,
        record: "example.library://episode/start <=> example.tracker://show/42\n",
      });
      saves += 1;
      return { fingerprint: "updated" };
    },
  });
  await page.goto("/synchronization?tab=findings");
  const latest = page.getByRole("region", { name: "Latest findings" });
  await expect(latest.getByRole("heading", { name: "Needs attention" })).toBeVisible();
  const summary = latest.getByRole("button", { name: /No destination match/ });
  await expect(summary).toContainText("2,051 items");
  expect(reads).toEqual([]);
  await summary.click();
  const details = latest.getByRole("list", { name: "Finding details" });
  const actions = details.getByRole("button", { name: "Actions for First light" });
  await actions.click();
  await expect(page.getByRole("menuitem", { name: "Find mappings" })).toHaveAttribute("href", /endpoint=example/);
  await page.keyboard.press("Escape");
  await expect(actions).toBeFocused();
  await latest.getByRole("button", { name: "Load more items" }).click();
  await expect(details.getByText("Second light", { exact: true })).toBeVisible();
  expect(reads).toEqual([null, "1"]);

  const map = latest.getByRole("button", { name: "Map item" });
  await map.click();
  const editor = page.getByRole("dialog", { name: "New mapping" });
  await expect(editor.getByRole("region", { name: "Left side" })).toContainText(first.reference);
  await editor.getByRole("button", { name: "Choose an entry" }).click();
  const picker = page.getByRole("dialog", { name: "Choose an entry" });
  await expect(picker.getByRole("combobox", { name: "Search catalog" })).toHaveValue("Lighthouse");
  await picker.getByRole("option", { name: "Lighthouse" }).click();
  expect(searches).toEqual([{ search: "Lighthouse", libraryId: destinationId }]);
  await editor.getByRole("button", { name: "Create mapping" }).click();
  await expect(details.getByRole("status")).toContainText("Mapping saved.");
  await expect(map).toBeFocused();
  expect(saves).toBe(1);

  await actions.press("ArrowDown");
  await page.getByRole("menuitem", { name: "Open item" }).click();
  await expect(inspector(page, "First light")).toBeVisible();
});

test("an item's menu in a run closes without closing the run", async ({ page }) => {
  await mockApi(page, {
    "GET /connections": [connection()],
    "GET /sync/runs/*": runDetail({ run: { findingCount: finding.count } }),
    "GET /sync/findings": { groups: [finding], nextCursor: null },
    "GET /sync/findings/*/items": { items: [first], nextCursor: null },
  });
  await page.goto(`/synchronization?run=${runId}`);
  const dialog = page.getByRole("dialog", { name: "Library merge" });
  await dialog.getByRole("button", { name: /No destination match/ }).click();
  const actions = dialog.getByRole("button", { name: "Actions for First light" });
  await actions.click();
  await expect(page.getByRole("menuitem", { name: "Open item" })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("menu")).toHaveCount(0);
  await expect(dialog).toBeVisible();
});
