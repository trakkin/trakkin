import assert from "node:assert/strict";
import { test } from "node:test";
import { catalogLayout, maxCatalogLimit } from "#/routes/catalog/page-layout.ts";

test("catalog grids fit complete rows within the measured space and API limit", () => {
  for (const [width, height] of [
    [274, 142],
    [314, 308],
    [344, 455],
    [512, 480],
    [1130, 680],
    [3530, 1880],
  ]) {
    for (const flat of [true, false]) {
      const { limit, columns, gap, rowHeight } = catalogLayout(width, height, 16, "grid", flat);
      assert.ok(limit >= 1 && limit <= maxCatalogLimit);
      assert.equal(limit % columns, 0);
      const rows = limit / columns;
      const remaining = height - rows * rowHeight - (rows - 1) * gap;
      assert.ok(remaining >= 0 && remaining < rows);
      assert.ok((width - (columns - 1) * gap) / columns >= 96);
    }
  }
});

test("list rows leave space for a desktop header and stacked labels on phones", () => {
  const height = 600;
  const desktop = catalogLayout(800, height, 16, "list", false);
  const mobile = catalogLayout(350, height, 16, "list", false);
  const flat = catalogLayout(350, height, 16, "list", true);
  assert.ok(desktop.limit * desktop.rowHeight < height);
  assert.ok(flat.rowHeight > mobile.rowHeight);
  assert.ok(flat.limit < mobile.limit);
});

test("a short viewport always requests at least one item", () => {
  for (const view of ["grid", "list"] as const) {
    assert.equal(catalogLayout(10, 8, 16, view, false).limit, 1);
  }
});
