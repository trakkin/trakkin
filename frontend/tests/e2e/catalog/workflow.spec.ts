import type { Item } from "$/lib/api/generated/client";
import { utf8Hex } from "$/lib/api/scalars";
import { connection, fallback, json, mockApi, refreshScan, source, sourceId } from "$tests/support/api";
import { expect, expectNoHorizontalOverflow, test } from "$tests/support/app";

test("browses a library by level, searches titles and reads it again", async ({ page }) => {
  const prefix = `/api/v1/sources/${sourceId}`;
  const show: Item = {
    key: "media/northstar",
    title: "Northstar",
    capabilityProfile: "show",
    order: [],
    metadata: {},
    addresses: [],
    alternates: [],
    extents: [],
  };
  const episode: Item = {
    ...show,
    key: "episode/3",
    title: "Third episode",
    parent: show.key,
    addresses: [{ kind: "reference", reference: "dev.trakkin.fixture://episode/3" }],
    state: { tracked: true, fields: [{ field: { kind: "completed" }, value: { kind: "flag", value: true } }] },
  };
  const searches: string[] = [];
  let scans = 0;
  await mockApi(page, async (route) => {
    const { pathname, searchParams } = new URL(route.request().url());
    if (pathname === "/api/v1/connections") return json(route, [{ ...connection, sources: [source] }]);
    if (pathname === `${prefix}/items`) {
      const search = searchParams.get("search");
      if (search) searches.push(search);
      if (search === "missing") return json(route, { entries: [] });
      if (searchParams.get("parent") === show.key)
        return json(route, { entries: [{ item: episode, hasChildren: false }] });
      return json(route, { entries: [{ item: show, hasChildren: true }] });
    }
    if (pathname === `${prefix}/items/${utf8Hex(show.key)}`) return json(route, show);
    if (pathname === `${prefix}/scans`) {
      scans += 1;
      return json(route, refreshScan("queued"));
    }
    if (pathname === `${prefix}/scans/latest`) return json(route, scans ? refreshScan() : null);
    return fallback(route);
  });
  await page.goto("/catalog");
  await page.getByRole("link", { name: "Fixture Catalog" }).click();
  await page.getByRole("link", { name: "Northstar" }).click();
  const row = page.getByRole("row", { name: /Third episode/ });
  await expect(row).toContainText("dev.trakkin.fixture://episode/3");
  await expect(row.getByLabel("Completed")).toBeVisible();
  await page.getByRole("textbox", { name: "Search titles" }).fill("missing");
  await expect(page.getByRole("heading", { name: "Nothing matches this search" })).toBeVisible();
  await page.getByRole("button", { name: "Clear search" }).last().click();
  await expect(row).toBeVisible();
  expect(searches).toEqual(["missing"]);
  await page.getByRole("button", { name: "Read the library again" }).click();
  await expect(page.getByText(/^Read /)).toBeVisible();
  expect(scans).toBe(1);
  await expectNoHorizontalOverflow(page);
});
