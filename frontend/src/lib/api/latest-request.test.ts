import assert from "node:assert/strict";
import { test } from "node:test";
import { latestRequest } from "#/lib/api/latest-request.ts";

test("latest request aborts superseded work and composes with its lifetime", () => {
  const requests = latestRequest();
  const lifetime = new AbortController();
  const first = requests.start(lifetime.signal);
  const next = requests.start(lifetime.signal);
  assert.equal(first.aborted, true);
  assert.equal(next.aborted, false);
  lifetime.abort();
  assert.equal(next.aborted, true);
  const last = requests.start();
  requests.cancel();
  assert.equal(last.aborted, true);
});
