import assert from "node:assert/strict";
import { test } from "node:test";
import { artworkImages, iconImages } from "#/lib/presentation/artwork.ts";

test("shapes and icons that were not supplied are skipped", () => {
  assert.deepEqual(artworkImages({ portrait: null, landscape: "/landscape", square: null }, "portrait"), [
    { src: "/landscape", fit: "cover" },
  ]);
  assert.deepEqual(artworkImages({ portrait: null, landscape: null, square: null }, "square"), []);
  assert.deepEqual(iconImages(null, "/provider"), [{ src: "/provider", fit: "cover" }]);
  assert.deepEqual(iconImages(null, null), []);
});
