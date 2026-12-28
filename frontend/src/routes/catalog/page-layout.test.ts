import { strict as assert } from "node:assert";
import test from "node:test";
import { catalogLayout, maxCatalogLimit } from "#/routes/catalog/page-layout.ts";

test("catalog grids fit complete rows within the measured space and API limit", () => {
  for (const [width, height] of [
    [274, 142],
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

test("list capacity accounts for the header, borders and stacked ancestor labels", () => {
  assert.equal(catalogLayout(800, 554, 16, "list", false).limit, 10);
  assert.equal(catalogLayout(800, 553, 16, "list", false).limit, 9);
  assert.equal(catalogLayout(350, 522, 16, "list", false).limit, 10);
  assert.equal(catalogLayout(350, 522, 16, "list", true).limit, 7);
});

test("short phone grids use the available width and keep room for progress and ancestry", () => {
  for (const flattened of [true, false]) {
    const grid = catalogLayout(314, 308, 16, "grid", flattened);
    assert.ok(grid.columns >= 2);
    assert.ok(grid.limit >= 4);
    assert.ok(grid.rowHeight >= 128 + (flattened ? 20 : 0));
  }
});

test("a short viewport always requests at least one item", () => {
  for (const view of ["grid", "list"] as const) {
    assert.equal(catalogLayout(10, 8, 16, view, false).limit, 1);
  }
});
