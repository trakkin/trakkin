import assert from "node:assert/strict";
import { test } from "node:test";
import { loadSourceDirectory } from "#/lib/api/source-directory.ts";

test("loads one workspace snapshot and separates selectable libraries from retained ones", async (context) => {
  const providerId = "Opaque/Provider?Case=YES";
  const requests: string[] = [];
  context.mock.method(globalThis, "fetch", async (path: string) => {
    requests.push(path);
    assert.equal(path, "/api/v1/connections");
    return Response.json([
      {
        id: "ready",
        providerId,
        providerName: " Library service ",
        status: "ready",
        sources: [
          { id: "included", included: true, availability: "available" },
          { id: "missing", included: true, availability: "unavailable" },
          { id: "excluded", included: false, availability: "available" },
        ],
      },
      {
        id: "disabled",
        providerId,
        status: "disabled",
        sources: [{ id: "disabled-source", included: true, availability: "available" }],
      },
    ]);
  });
  const directory = await loadSourceDirectory();
  assert.deepEqual(requests, ["/api/v1/connections"]);
  assert.deepEqual(
    directory.sources.map(({ source }) => source.id),
    ["included", "missing"],
  );
  assert.deepEqual(
    directory.unavailable.map(({ source }) => source.id),
    ["excluded", "disabled-source"],
  );
  assert.equal(directory.sources[0].connection.providerId, providerId);
  assert.equal(directory.sources[0].providerName, "Library service");
});
