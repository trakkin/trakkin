import assert from "node:assert/strict";
import { test } from "node:test";
import { CatalogPages } from "#/routes/catalog/catalog-pages.ts";
import { catalogEntry } from "#tests/support/catalog.ts";

function catalog(size: number) {
  const requests: [number, number][] = [];
  const fetch = (limit: number, cursor = "0") => {
    const start = Number(cursor);
    requests.push([start, limit]);
    const end = Math.min(size, start + limit);
    const entries = Array.from({ length: end - start }, (_, i) => {
      const key = String(start + i);
      return catalogEntry(key, key);
    });
    return Promise.resolve({ entries, nextCursor: end < size ? String(end) : null });
  };
  return { fetch, requests };
}

test("resizing seeks from the nearest known boundary and returns the last partial page", async () => {
  const pages = new CatalogPages();
  const { fetch, requests } = catalog(13);
  const { signal } = new AbortController();
  await pages.read(0, 8, fetch, signal);
  const page = await pages.read(10, 5, fetch, signal);
  assert.deepEqual(requests, [
    [0, 8],
    [8, 2],
    [10, 5],
  ]);
  assert.deepEqual(
    page.entries.map(({ item }) => item.key),
    ["10", "11", "12"],
  );
  assert.equal(page.nextCursor, null);
});

test("an aborted page cannot seed a later request with a stale cursor", async () => {
  const pages = new CatalogPages();
  const { fetch, requests } = catalog(10);
  const controller = new AbortController();
  const pending = pages.read(0, 4, fetch, controller.signal);
  controller.abort();
  await assert.rejects(pending, { name: "AbortError" });
  await pages.read(4, 4, fetch, new AbortController().signal);
  assert.deepEqual(requests, [
    [0, 4],
    [0, 4],
    [4, 4],
  ]);
});
