import assert from "node:assert/strict";
import { test } from "node:test";
import { waitForDiscovery } from "#/lib/api/connections.ts";
import type { ConnectionDiscovery } from "#/lib/api/generated/client.ts";

const discoveryTask: ConnectionDiscovery = {
  id: "discovery",
  connectionId: "connection",
  terminal: false,
  cancelRequested: false,
  createdAt: 0,
  status: "running",
};

test("discovery polls only the task already started by the workflow", async (context) => {
  context.mock.timers.enable({ apis: ["setTimeout"] });
  const paths: string[] = [];
  context.mock.method(globalThis, "fetch", async (path: string) => {
    paths.push(path);
    if (path.endsWith("/discovery")) return Response.json({ id: "discovery", terminal: true, status: "succeeded" });
    return Response.json([]);
  });
  const pending = waitForDiscovery("connection", discoveryTask, new AbortController().signal);
  context.mock.timers.tick(250);
  assert.deepEqual(await pending, []);
  assert.deepEqual(paths, ["/api/v1/connections/connection/discovery", "/api/v1/connections/connection/sources"]);
});

test("discovery preserves failed and cancelled messages without listing sources", async (context) => {
  context.mock.method(globalThis, "fetch", () => assert.fail("Terminal tasks must not fetch"));
  for (const status of ["failed", "cancelled"]) {
    await assert.rejects(
      waitForDiscovery("connection", { ...discoveryTask, terminal: true, status }, new AbortController().signal),
      {
        message: status === "cancelled" ? "Source discovery was cancelled." : "Sources could not be discovered.",
      },
    );
  }
});

test("a replaced discovery cannot satisfy a wait for the original task", async (context) => {
  context.mock.timers.enable({ apis: ["setTimeout"] });
  context.mock.method(globalThis, "fetch", async (path: string) => {
    assert.equal(path, "/api/v1/connections/connection/discovery");
    return Response.json({ ...discoveryTask, id: "replacement", terminal: true, status: "succeeded" });
  });
  const pending = waitForDiscovery("connection", discoveryTask, new AbortController().signal);
  const rejected = assert.rejects(pending, { message: "Source discovery was replaced. Discover sources again." });
  context.mock.timers.tick(250);
  await rejected;
});
