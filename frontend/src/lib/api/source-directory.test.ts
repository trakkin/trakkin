import assert from "node:assert/strict";
import { test } from "node:test";
import { loadSourceDirectory } from "$/lib/api/source-directory";

test("lists the libraries of every connection", async (context) => {
  const films = { id: "films", displayName: "Films" };
  const shows = { id: "shows", displayName: "Shows" };
  const home = { id: "home", displayName: "Home", sources: [films, shows] };
  const empty = { id: "empty", displayName: "Empty", sources: [] };
  context.mock.method(globalThis, "fetch", async (path: string) => {
    assert.equal(path, "/api/v1/connections");
    return Response.json([empty, home]);
  });
  assert.deepEqual(await loadSourceDirectory(), [
    { connection: home, source: films },
    { connection: home, source: shows },
  ]);
});
