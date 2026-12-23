import assert from "node:assert/strict";
import { test } from "node:test";
import { ApiRequestError, generatedFetch, getErrorMessage } from "#/lib/api/client.ts";
import {
  createConnection,
  downloadLogs,
  getBinaryAsset,
  getInspectProviderReleaseUrl,
  getQueryMappingsUrl,
  getSourceDiscovery,
  getUpdateMappingSourceUrl,
  inspectConnection,
  removeProvider,
  streamLogs,
} from "#/lib/api/generated/client.ts";
import { serverHref, setServerRoot } from "#/lib/api/paths.ts";
import { clearSession, setSession } from "#/lib/state/session.ts";

test("generated URLs encode each path segment and preserve query values", () => {
  assert.equal(getUpdateMappingSourceUrl("personal/source"), "/api/v1/mappings/sources/personal%2Fsource");
  assert.equal(
    getInspectProviderReleaseUrl("source/%", "example/provider", "1.0.0"),
    "/api/v1/provider-sources/source%2F%25/providers/example%2Fprovider/releases/1.0.0",
  );
  const url = new URL(
    getQueryMappingsUrl({ search: "title & date", cursor: "cursor/%", expectedFingerprint: "revision" }),
    "http://localhost",
  );
  assert.equal(url.searchParams.get("search"), "title & date");
  assert.equal(url.searchParams.get("cursor"), "cursor/%");
  assert.equal(url.searchParams.get("expectedFingerprint"), "revision");
});

test("server paths use the deployment root without rewriting external URLs", async (context) => {
  const path = "/api/v1/mappings/sources/personal%2Fsource?search=a%26b";
  assert.equal(serverHref(path), path);
  setServerRoot("/preview/reader/");
  context.after(() => setServerRoot("/"));
  context.mock.method(globalThis, "fetch", async (input: string) => {
    assert.equal(input, "/preview/reader" + path);
    return Response.json({});
  });
  await generatedFetch(path);
  assert.equal(serverHref("/activity"), "/preview/reader/activity");
  assert.equal(serverHref("https://example.test/releases"), "https://example.test/releases");
  assert.equal(serverHref("//example.test/releases"), "//example.test/releases");
});

test("generated JSON commands preserve case-insensitive header overrides", async (context) => {
  const input = { providerId: "fixture", displayName: "Fixture", settings: [], secrets: [] };
  context.mock.method(globalThis, "fetch", async (_path: string, options: RequestInit) => {
    const headers = new Headers(options.headers);
    assert.equal(headers.get("content-type"), "application/vnd.trakkin+json");
    assert.equal(headers.get("x-request-id"), "review");
    assert.equal(options.method, "POST");
    assert.deepEqual(JSON.parse(options.body as string), input);
    return Response.json({});
  });
  for (const headers of [
    new Headers({ "content-type": "application/vnd.trakkin+json", "x-request-id": "review" }),
    [
      ["content-type", "application/vnd.trakkin+json"],
      ["x-request-id", "review"],
    ] as [string, string][],
    { "content-type": "application/vnd.trakkin+json", "x-request-id": "review" },
  ]) {
    await createConnection(input, { headers });
  }
});

test("generated operations distinguish empty bodies and JSON null", async (context) => {
  context.mock.method(globalThis, "fetch", async () => Response.json(null));
  assert.equal(await getSourceDiscovery("connection"), null);
  await assert.rejects(removeProvider("provider"), { code: "unexpected_response" });
  context.mock.method(globalThis, "fetch", async () => new Response(null, { status: 200 }));
  assert.equal(await removeProvider("provider"), undefined);
  context.mock.method(globalThis, "fetch", async () => new Response(null, { status: 204 }));
  assert.equal(await removeProvider("provider"), undefined);
  await assert.rejects(inspectConnection("connection"), { code: "unexpected_response" });
});

test("generated stream and asset operations leave bytes unconsumed", async (context) => {
  const logs = '{"event":"first"}\n{"event":"second"}\n';
  for (const [read, payload, mediaType] of [
    [downloadLogs, logs, "application/x-ndjson; charset=utf-8"],
    [streamLogs, "event: log\ndata: {}\n\n", "text/event-stream"],
    [() => getBinaryAsset("source", "62", "63", "64"), new Uint8Array([0, 128, 255]), "image/png"],
  ] as const) {
    const response = new Response(payload, { headers: { "content-type": mediaType } });
    context.mock.method(globalThis, "fetch", async () => response);
    assert.equal(await read(), response);
    assert.equal(response.bodyUsed, false);
    assert.deepEqual(
      new Uint8Array(await response.arrayBuffer()),
      typeof payload === "string" ? new TextEncoder().encode(payload) : payload,
    );
  }
  context.mock.method(globalThis, "fetch", async () => Response.json({ fallback: true }));
  await assert.rejects(downloadLogs(), { code: "unexpected_response" });
});

test("generated JSON operations reject malformed data and unrelated media types", async (context) => {
  for (const [body, contentType] of [
    ["", "application/json"],
    ["{bad", "application/json"],
    ["null", "text/plain"],
    ["<!doctype html>", "text/html"],
    ['{"x":1}\n', "application/x-ndjson"],
  ]) {
    context.mock.method(
      globalThis,
      "fetch",
      async () => new Response(body, { headers: { "content-type": contentType } }),
    );
    await assert.rejects(inspectConnection("connection"), { code: "unexpected_response", status: 200 });
  }
  context.mock.method(
    globalThis,
    "fetch",
    async () =>
      new Response('{"settings":[]}', { headers: { "content-type": "application/vnd.trakkin+json; charset=utf-8" } }),
  );
  assert.deepEqual(await inspectConnection("connection"), { settings: [] });
});

test("JSON requests use structured errors and non-JSON error fallbacks", async (context) => {
  const problem = { path: "record", code: "invalid", message: "Invalid record" };
  context.mock.method(globalThis, "fetch", async () =>
    Response.json({ code: "invalid_mapping", message: "Bad mapping", fieldProblems: [problem] }, { status: 422 }),
  );
  await assert.rejects(generatedFetch("/json"), (error: unknown) => {
    assert.ok(error instanceof ApiRequestError);
    assert.equal(error.status, 422);
    assert.equal(error.code, "invalid_mapping");
    assert.equal(error.message, "Bad mapping");
    assert.deepEqual(error.fieldProblems, [problem]);
    assert.equal(getErrorMessage(error, "Unavailable"), "Bad mapping: Invalid record");
    return true;
  });
  context.mock.method(globalThis, "fetch", async () => new Response("Unavailable", { status: 503 }));
  await assert.rejects(generatedFetch("/json"), (error: unknown) => {
    assert.ok(error instanceof ApiRequestError);
    assert.equal(error.status, 503);
    assert.equal(error.code, "unexpected_response");
    assert.equal(error.message, "Request failed with status 503");
    assert.deepEqual(error.fieldProblems, []);
    return true;
  });
});

test("malformed structured errors use the status fallback", async (context) => {
  for (const payload of [
    null,
    [],
    { code: "invalid" },
    { code: 42, message: "Invalid", fieldProblems: [] },
    { code: "invalid", message: "Invalid", fieldProblems: null },
    { code: "invalid", message: "Invalid", fieldProblems: [null] },
    { code: "invalid", message: "Invalid", fieldProblems: [{ path: "record", code: "invalid" }] },
  ]) {
    context.mock.method(globalThis, "fetch", async () => Response.json(payload, { status: 502 }));
    await assert.rejects(generatedFetch("/json"), (error: unknown) => {
      assert.ok(error instanceof ApiRequestError);
      assert.equal(error.code, "unexpected_response");
      assert.equal(getErrorMessage(error, "Unavailable"), "Request failed with status 502");
      return true;
    });
  }
  assert.equal(getErrorMessage(new Error("Network unavailable"), "Unavailable"), "Network unavailable");
  assert.equal(getErrorMessage(new Error(""), "Unavailable"), "Unavailable");
  assert.equal(getErrorMessage("Network unavailable", "Unavailable"), "Unavailable");
});

test("a session change cancels a response still decoding its JSON body", async (context) => {
  context.after(clearSession);
  const decoding = Promise.withResolvers<void>();
  const gate = Promise.withResolvers<void>();
  const response = Response.json({ stale: true });
  context.mock.method(response, "json", async () => {
    decoding.resolve();
    await gate.promise;
    return { stale: true };
  });
  context.mock.method(globalThis, "fetch", async () => response);
  const pending = generatedFetch("/api/v1/connections");
  await decoding.promise;
  setSession({
    user: { id: "11111111-1111-4111-8111-111111111111", name: "Reader", admin: false },
    setupRequired: false,
    authenticationDisabled: false,
    canDisableAuthentication: false,
    password: true,
    oidc: false,
  });
  gate.resolve();
  await assert.rejects(pending, { name: "AbortError" });
});

test("a caller can cancel a generated command after fetch starts", async (context) => {
  const controller = new AbortController();
  const started = Promise.withResolvers<AbortSignal>();
  const response = Promise.withResolvers<Response>();
  context.mock.method(globalThis, "fetch", (_path: string, options: RequestInit) => {
    assert.ok(options.signal);
    started.resolve(options.signal);
    return response.promise;
  });
  const pending = inspectConnection("connection", { signal: controller.signal });
  const rejection = assert.rejects(pending, { name: "AbortError" });
  const signal = await started.promise;
  controller.abort();
  assert.equal(signal.aborted, true);
  response.resolve(Response.json({ settings: [] }));
  await rejection;
});
