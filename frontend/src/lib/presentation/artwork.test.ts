import assert from "node:assert/strict";
import { test } from "node:test";
import { artworkImages, iconImages } from "#/lib/presentation/artwork.ts";

const artwork = { portrait: "/portrait", landscape: "/landscape", square: "/square" };

test("each slot prefers its own shape and then the shapes that fit it best", () => {
  assert.deepEqual(artworkImages(artwork, "portrait"), [
    { src: "/portrait", fit: "cover" },
    { src: "/square", fit: "contain" },
    { src: "/landscape", fit: "cover" },
  ]);
  assert.deepEqual(artworkImages(artwork, "landscape"), [
    { src: "/landscape", fit: "cover" },
    { src: "/portrait", fit: "cover" },
    { src: "/square", fit: "contain" },
  ]);
  assert.deepEqual(artworkImages(artwork, "square"), [
    { src: "/square", fit: "cover" },
    { src: "/portrait", fit: "contain" },
    { src: "/landscape", fit: "cover" },
  ]);
});

test("shapes and icons that were not supplied are skipped", () => {
  assert.deepEqual(artworkImages({ portrait: null, landscape: "/landscape", square: null }, "portrait"), [
    { src: "/landscape", fit: "cover" },
  ]);
  assert.deepEqual(artworkImages({ portrait: null, landscape: null, square: null }, "square"), []);
  assert.deepEqual(iconImages(null, "/provider"), [{ src: "/provider", fit: "cover" }]);
  assert.deepEqual(iconImages(null, null), []);
});
