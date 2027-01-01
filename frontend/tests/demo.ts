import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { setTimeout as delay } from "node:timers/promises";
import { waitForDiscovery } from "#/lib/api/connections.ts";
import * as api from "#/lib/api/generated/client.ts";
import { serverHref, setServerRoot } from "#/lib/api/paths.ts";
import { utf8Hex } from "#/lib/api/scalars.ts";

const [, , session, action, provider, item] = process.argv;
const {
  port,
  root,
  services,
  token,
  digests,
  secondPart,
  empty,
  stale,
}: {
  secondPart: number | null;
  empty: boolean;
  stale: boolean;
  port: number;
  root: string;
  services: number;
  token: string;
  digests: Record<string, string>;
} = JSON.parse(await readFile(session, "utf8"));
setServerRoot(root);
const origin = `http://127.0.0.1:${port}`;
const endpoint = `http://127.0.0.1:${services}`;
const repositoryUrl = "https://ghcr.io/trakkin/trakkin-providers";
const video = "https://github.com/trakkin/trakkin-mappings-video.git";
const print = "https://github.com/trakkin/trakkin-mappings-print.git";
const policyName = "Simkl \u2192 AniList";
const listPolicyName = "Watchlist to Weekend, with private notes";
const request = globalThis.fetch;
const signIn = await request(new URL(serverHref(api.getSignInUrl()), origin), {
  method: "POST",
  headers: { "Content-Type": "application/json" },
  body: JSON.stringify({ username: "demo", password: "trakkin-demo" }),
});
assert.equal(signIn.status, 204);
const cookie = signIn.headers.get("set-cookie")?.split(";")[0];
assert.ok(cookie);
globalThis.fetch = (input, init) => {
  const url = new URL(input instanceof Request ? input.url : input, origin);
  const headers = new Headers(init?.headers);
  if (url.origin === origin) headers.set("Cookie", cookie);
  return request(url, { ...init, headers, redirect: "error" });
};

async function wait<T>(label: string, poll: () => Promise<T | undefined>) {
  const deadline = Date.now() + 300_000;
  while (Date.now() < deadline) {
    const value = await poll();
    if (value !== undefined) return value;
    await delay(100);
  }
  throw new Error(`Timed out waiting for ${label}`);
}

async function scan(id: string) {
  const discovery = await api.startDiscovery(id);
  const libraries = await waitForDiscovery(id, discovery, AbortSignal.timeout(300_000));
  assert.equal(libraries.length, 1);
  const [library] = libraries;
  if (!library.included) await api.selectConnectionLibraries(id, { libraryIds: [library.id] });
  const scan = await api.startScan(library.id);
  await wait("scan", async () => {
    const latest = await api.getLatestScan(library.id);
    if (!latest || latest.id !== scan.id || latest.status === "queued" || latest.status === "running") return;
    assert.equal(latest.status, "complete", latest.error ?? "Scan failed");
    return latest;
  });
  return library.id;
}

async function seed() {
  const source = (await api.listProviderSources()).find((s) => s.repositoryUrl === repositoryUrl);
  assert(source, "Missing provider registry");
  await api.refreshProviderSource(source.id);
  const providers = await api.listProviders();
  const connections = await api.listConnections();
  const libraries = new Map<string, string>();
  for (const [namespace, digest] of Object.entries(digests)) {
    const providerId = `${source.id}/${namespace}`;
    const version = "1.0.0";
    let installed = providers.find((p) => p.providerId === providerId);
    if (!installed) {
      const release = await api.inspectProviderRelease(source.id, providerId, version);
      assert.equal(release.indexDigest, digest);
      installed = await api.installProvider({
        sourceId: source.id,
        providerId,
        version,
        indexDigest: digest,
        updatePolicy: "manual",
      });
    }
    console.log(`Connecting ${installed.name ?? namespace}...`);
    const connection =
      connections.find((c) => c.providerId === providerId) ??
      (await api.createConnection({
        providerId,
        displayName: namespace === "dev.trakkin.jellyfin" ? "Living room" : (installed.name ?? namespace),
        settings: [{ key: "port", value: { kind: "text", value: String(services) } }],
        secrets: [{ key: "token", value: utf8Hex(token) }],
      }));
    libraries.set(namespace, await scan(connection.id));
  }
  await wait("mapping import", async () => {
    const { sources } = await api.listMappingSources();
    for (const url of [video, print]) {
      const corpus = sources.find((s) => s.url === url);
      assert(corpus && !corpus.lastError, corpus?.lastError ?? "Missing " + url);
      if (!corpus.revision) return;
    }
    return true;
  });
  const tv = libraries.get("dev.trakkin.simkl");
  const anime = libraries.get("dev.trakkin.anilist");
  assert(tv && anime, "Missing fixture libraries");
  await prepareReview(policyName, {
    sources: [tv],
    destinations: [anime],
    rules: { createEntries: true, startRepeats: true },
    channels: [
      { channel: "progress", resolver: "union" },
      { channel: "status", resolver: "precedence" },
      { channel: "completions", resolver: "maximum" },
    ],
  });
  await prepareReview(listPolicyName, {
    sources: [tv],
    destinations: [anime],
    channels: [{ channel: "notes", resolver: "unanimous" }],
    memberships: [
      { source: tv, sourceList: "watchlist", destination: anime, destinationList: "weekend", mirror: true },
    ],
  });
}

async function prepareReview(name: string, route: api.Route) {
  const policy =
    (await api.listPolicies()).find((p) => p.draft.name === name) ??
    (await api.createPolicy({
      name,
      enabled: false,
      review: true,
      route,
    }));
  const { run } = await api.startRun(policy.id, { preview: false });
  const detail = await wait("planning", async () => {
    const detail = await api.getRun(run.id);
    if (!["queued", "planning"].includes(detail.run.status)) return detail;
  });
  assert.equal(detail.run.status, "awaiting_review");
  assert(detail.impact.pending > 0);
  console.log(`${name}: ${detail.impact.pending} changes ready to review`);
}

async function checkLists() {
  const { runs } = await api.listRuns({ status: "awaiting_review" });
  const run = runs.find((run) => run.name === listPolicyName);
  assert(run, "Missing list and note review");
  const { impact } = await api.getRun(run.id);
  assert.equal(impact.pending, 3);
  assert.equal(impact.listRemovals, 1);
  assert.equal(impact.noteChanges, 2);
  await api.reviewRun(run.id, { reviewToken: run.reviewToken, decision: { action: "approve" } });
  const result = await wait("list and note changes", async () => {
    const detail = await api.getRun(run.id);
    if (detail.run.status !== "applying") return detail;
  });
  assert.equal(result.run.status, "completed");
  for (const { status, document, error } of result.writes) {
    assert.equal(status, "applied", error ?? "Write not confirmed");
    const item = await api.getItem(document.destination, utf8Hex(document.itemKey));
    for (const { field, value } of document.fields) {
      const observed = item.state?.fields.find((entry) => entry.field.kind === field.kind);
      assert.deepEqual(observed?.field, field);
      assert.deepEqual(observed?.value, value);
    }
  }
  console.log("Verified list additions, removals and private notes");
}

async function check() {
  assert.match(await (await fetch(root)).text(), /<html/);
  const [source] = await api.listProviderSources();
  assert.equal(source.repositoryUrl, repositoryUrl);
  const mappings = (await api.listMappingSources()).sources.filter((s) => s.kind === "git");
  assert.deepEqual(
    mappings.map((s) => [s.url, s.branch]),
    [
      [video, "v1"],
      [print, "v1"],
    ],
  );
  if (empty) {
    assert.deepEqual(await api.listConnections(), []);
    assert.deepEqual(await api.listPolicies(), []);
    console.log("Verified an empty demo");
    return;
  }
  const expectedProviders = ["anilist", "emby", "jellyfin", "myanimelist", "plex", "simkl"];
  assert.deepEqual(
    new Set(source.availableProviders.map((provider) => provider.providerId)),
    new Set(expectedProviders.map((name) => source.id + "/dev.trakkin." + name)),
  );
  for (const provider of source.availableProviders) {
    const release = await api.inspectProviderRelease(source.id, provider.providerId, provider.versions[0]);
    assert(release.name && release.icon, "Missing provider details for " + provider.providerId);
  }
  const audit = await api.listAuditEvents({ resource: "Providers" });
  for (const installed of await api.listProviders()) {
    const name = installed.name ?? installed.providerId;
    assert(
      audit.events.some(({ target }) => target?.includes(name)),
      `Missing installation history for ${name}`,
    );
  }
  const policy = (await api.listPolicies()).find((p) => p.draft.name === policyName);
  assert(policy, "Missing demo policy");
  const { runs } = await api.listRuns({ policyId: policy.id, status: "awaiting_review" });
  assert.equal(runs.length, 1, "Expected one demo run awaiting review");
  const [run] = runs;
  const [destination] = policy.draft.route.destinations;
  const expected = new Map([["1", secondPart === null ? 15 : 12]]);
  if (secondPart !== null) expected.set(String(secondPart), 3);
  if (stale) expected.set("1", 3);
  const selected = async () => {
    const rows: api.WriteDetail[] = [];
    let cursor: string | undefined;
    do {
      const page = await api.listRunWrites(run.id, { cursor });
      rows.push(
        ...page.writes.filter((w) => w.document.destination === destination && expected.has(w.document.itemKey)),
      );
      cursor = page.nextCursor ?? undefined;
    } while (cursor && rows.length < expected.size);
    assert.equal(rows.length, expected.size);
    assert.deepEqual(new Set(rows.map((w) => w.document.itemKey)), new Set(expected.keys()));
    return rows;
  };
  const writes = (await selected()).map((w) => w.id);
  await api.reviewRun(run.id, { reviewToken: run.reviewToken, writes, decision: { action: "approve" } });
  const settled = await wait("native writes", async () => {
    const rows = await selected();
    if (rows.some((row) => ["queued", "dispatching", "reading_back"].includes(row.status))) return;
    for (const row of rows) {
      if (stale && row.document.itemKey === "1") {
        assert.equal(row.status, "cancelled", "A changed destination must be planned again");
        assert.equal(row.attempts, 0, "A stale proposal must not be sent");
      } else {
        assert.equal(row.status, "applied", row.error ?? "Write not confirmed");
      }
    }
    return rows;
  });
  for (const { document } of settled) {
    const { itemKey } = document;
    const item = await api.getItem(destination, utf8Hex(itemKey));
    const progress = item.state?.fields.find(({ field }) => field.kind === "progress" && field.axis === "episode");
    assert.deepEqual(progress?.value, { kind: "count", value: expected.get(itemKey) });
  }
  const response = await fetch(`${endpoint}/services/anime-tracker/read`, {
    method: "POST",
    headers: { authorization: `Bearer ${token}`, "content-type": "application/json" },
    body: JSON.stringify([...expected.keys()]),
  });
  assert.equal(response.status, 200);
  const entries: { id: number; progress: number; revision: number }[] = await response.json();
  assert.deepEqual(
    entries.map(({ id, progress, revision }) => [String(id), progress, revision]),
    [...expected].map(([id, ticks]) => [id, ticks, 1]),
  );
  if (stale) console.log("Verified that a stale proposal left the newer destination value intact");
  else console.log(`Verified 15 episodes across ${expected.size === 1 ? "one entry" : "two entries"} on AniList`);
  await checkLists();
}

if (action === "seed") await seed();
else if (action === "check") await check();
else if (action === "change") {
  const state = await api.listMappingSources();
  const corpus = state.sources.find((s) => s.url === video);
  assert(corpus);
  await api.refreshMappingSource(corpus.id, { expectedFingerprint: state.fingerprint });
} else {
  const connections = (await api.listConnections()).filter((c) => c.providerId.endsWith(`/${provider}`));
  assert.equal(connections.length, 1);
  const [{ id }] = connections;
  if (action === "restore") await scan(id);
  else {
    assert.equal(action, "advance");
    const { path } = await api.getCallbackEndpoint(id);
    const result = await fetch(path, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify([item]),
    });
    assert.equal(result.status, 204);
  }
}
