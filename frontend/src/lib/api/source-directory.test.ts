import assert from "node:assert/strict";
import { test } from "node:test";
import { loadSourceDirectory } from "$/lib/api/source-directory";

test("loads one snapshot and separates selectable libraries from retained ones", async (context) => {
  const requests: string[] = [];
  context.mock.method(globalThis, "fetch", async (path: string) => {
    requests.push(path);
    return Response.json([
      {
        id: "connection",
        providerId: "dev.trakkin.fixture",
        status: "ready",
        sources: [
          { id: "available", availability: "available" },
          { id: "missing", availability: "unavailable" },
          { id: "removed", availability: "removed" },
        ],
      },
    ]);
  });
  const directory = await loadSourceDirectory();
  assert.deepEqual(requests, ["/api/v1/connections"]);
  assert.deepEqual(
    directory.sources.map(({ source }) => source.id),
    ["available", "missing"],
  );
  assert.deepEqual(
    directory.unavailable.map(({ source }) => source.id),
    ["removed"],
  );
  assert.equal(directory.sources[0].connection.id, "connection");
});
