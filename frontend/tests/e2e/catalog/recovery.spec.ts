import { utf8Hex } from "$/lib/api/scalars";
import { connection, connectionId, fallback, json, mockApi, runId, source, sourceId } from "$tests/support/api";
import { expect, test } from "$tests/support/app";
import { catalogEntry, catalogPage } from "$tests/support/catalog";

const library = `/api/v1/sources/${sourceId}`;
const run = {
  id: runId,
  reviewToken: "current",
  status: "completed",
  trigger: "recovery",
  name: "Restore Northstar",
  writeCount: 0,
  findingCount: 0,
  createdAt: 1,
};
const rating = { field: { kind: "rating" }, value: { kind: "rating", value: "8" } };

test("version history keeps saved fields across provider versions", async ({ page }) => {
  const entry = catalogEntry("Northstar", "movie/1");
  const note = { field: { kind: "note" }, value: { kind: "text", value: "Keep current note" } };
  const version = {
    revision: 7,
    retired: false,
    validUntil: 8,
    observedAt: 10,
    providerVersion: "1.0",
    item: { ...entry.item, state: { tracked: true, fields: [note, rating] } },
  };
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/connections") return json(route, [{ ...connection, sources: [source] }]);
    if (path === library + "/items") return json(route, catalogPage([entry]));
    if (path === `${library}/items/${utf8Hex(entry.item.key)}`) return json(route, entry.item);
    if (path === `${library}/items/${utf8Hex(entry.item.key)}/events`) return json(route, { events: [] });
    if (path === library + "/versions") return json(route, [version]);
    if (path === "/api/v1/sync/recoveries") {
      expect(route.request().postDataJSON().target).toEqual({
        kind: "item",
        source: sourceId,
        key: "movie/1",
        revision: 7,
        fields: [{ kind: "rating" }],
      });
      return json(route, { run, writes: [] });
    }
    if (path === "/api/v1/sync/runs/" + runId) return json(route, { run, writes: [] });
    return fallback(route);
  });
  await page.goto(`/catalog?connection=${connectionId}&source=${sourceId}`);
  await page.getByRole("button", { name: "Inspect Northstar" }).click();
  await page.getByRole("tab", { name: "State & history" }).click();
  await page.getByRole("button", { name: "Version history" }).click();
  await page.getByRole("button", { name: /Revision 7/ }).click();
  const ratingField = page.getByRole("checkbox", { name: /Rating/ });
  await expect(ratingField).toBeChecked();
  await page.getByRole("checkbox", { name: /Keep current note/ }).click();
  await ratingField.click();
  const preview = page.getByRole("button", { name: "Preview item restore" });
  await expect(preview).toBeDisabled();
  await ratingField.click();
  await preview.click();
  await expect(page).toHaveURL(/synchronization\?run=/);
});
