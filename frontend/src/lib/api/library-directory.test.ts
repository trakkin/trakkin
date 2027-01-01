import assert from "node:assert/strict";
import { test } from "node:test";
import { loadLibraryDirectory } from "#/lib/api/library-directory.ts";

test("one request lists the libraries and separates selectable ones from retained ones", async (context) => {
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
        libraries: [
          { id: "included", included: true, availability: "available" },
          { id: "missing", included: true, availability: "unavailable" },
          { id: "excluded", included: false, availability: "available" },
        ],
      },
      {
        id: "disabled",
        providerId,
        status: "disabled",
        libraries: [{ id: "disabled-library", included: true, availability: "available" }],
      },
    ]);
  });
  const directory = await loadLibraryDirectory();
  assert.deepEqual(requests, ["/api/v1/connections"]);
  assert.deepEqual(
    directory.libraries.map(({ library }) => library.id),
    ["included", "missing"],
  );
  assert.deepEqual(
    directory.unavailable.map(({ library }) => library.id),
    ["excluded", "disabled-library"],
  );
  assert.equal(directory.libraries[0].connection.providerId, providerId);
  assert.equal(directory.libraries[0].providerName, "Library service");
});
