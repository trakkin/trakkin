import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { setTimeout as delay } from "node:timers/promises";
import { waitForDiscovery } from "$/lib/api/connections";
import * as api from "$/lib/api/generated/client";
import { serverHref, setServerRoot } from "$/lib/api/paths";
import { utf8Hex } from "$/lib/api/scalars";

const [, , session, action, provider, item] = process.argv;
const {
  port,
  root,
  services,
  token,
  digests,
}: {
  port: number;
  root: string;
  services: number;
  token: string;
  digests: Record<string, string>;
} = JSON.parse(await readFile(session, "utf8"));
setServerRoot(root);
const origin = `http://127.0.0.1:${port}`;
const endpoint = `http://127.0.0.1:${services}`;
const repositoryUrl = `${endpoint}/demo/providers`;
const url = `${endpoint}/corpus.git`;
const policyName = "TV Tracker \u2192 Anime Tracker";
const listPolicyName = "Watchlist to Weekend, with private notes";
const request = globalThis.fetch;
const signIn = await request(new URL(serverHref(api.getLoginUrl()), origin), {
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
  const discovery = await api.startSourceDiscovery(id);
  const sources = await waitForDiscovery(id, discovery, AbortSignal.timeout(300_000));
  assert.equal(sources.length, 1);
  const [source] = sources;
  if (!source.included) await api.selectConnectionSources(id, { sourceIds: [source.id] });
  const scan = await api.startScan(source.id);
  await wait("scan", async () => {
    const latest = await api.latestScan(source.id);
    if (!latest || latest.id !== scan.id || latest.status === "queued" || latest.status === "running") return;
    assert.equal(latest.status, "complete", latest.error ?? "Scan failed");
    return latest;
  });
  return source.id;
}

async function seed() {
  const mappings = await api.mappingSources();
  if (!mappings.sources.some((s) => s.url === url)) {
    await api.createMappingSource({
      url,
      branch: "main",
      enabled: true,
      intervalMinutes: 5,
      displayName: "Demo \u00b7 shared mappings",
      expectedFingerprint: mappings.fingerprint,
    });
  }
  const source =
    (await api.listProviderSources()).find((s) => s.repositoryUrl === repositoryUrl) ??
    (await api.trustProviderSource({ repositoryUrl, trustExecution: true }));
  assert(!source.lastError, source.lastError ?? "Registry unavailable");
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
        displayName: installed.name ?? namespace,
        settings: [{ key: "port", value: { kind: "text", value: String(services) } }],
        secrets: [{ key: "token", value: utf8Hex(token) }],
      }));
    libraries.set(namespace, await scan(connection.id));
  }
  await api.refreshProviderSource(source.id);
  await wait("mapping import", async () => {
    const corpus = (await api.mappingSources()).sources.find((s) => s.url === url);
    assert(corpus && !corpus.lastError, corpus?.lastError ?? "Missing demo corpus");
    return corpus.revision ?? undefined;
  });
  const tv = libraries.get("example.tv-tracker");
  const anime = libraries.get("example.anime-tracker");
  assert(tv && anime, "Missing fixture libraries");
  await prepareReview(policyName, {
    sources: [tv],
    destinations: [anime],
    rules: { createEntries: true, startRepeats: true },
    selections: [
      { data: "progress", resolver: "union" },
      { data: "status", resolver: "precedence" },
      { data: "completions", resolver: "maximum" },
    ],
  });
  await prepareReview(listPolicyName, {
    sources: [tv],
    destinations: [anime],
    selections: [{ data: "notes", resolver: "unanimous" }],
    memberships: [
      { source: tv, sourceList: "watchlist", destination: anime, destinationList: "weekend", mirror: true },
    ],
  });
}

async function prepareReview(name: string, request: api.PreviewRequest) {
  const policy =
    (await api.policies()).find((p) => p.draft.name === name) ??
    (await api.createPolicy({
      name,
      enabled: false,
      review: true,
      schedule: { kind: "manual" },
      request,
    }));
  const { run } = await api.start(policy.id, { preview: false });
  const detail = await wait("planning", async () => {
    const detail = await api.run(run.id);
    if (!["queued", "planning"].includes(detail.run.status)) return detail;
  });
  assert.equal(detail.run.status, "awaiting_review");
  assert(detail.impact.pending > 0);
  console.log(`${name}: ${detail.impact.pending} changes ready to review`);
}

if (action === "seed") await seed();
else if (action === "change") {
  const state = await api.mappingSources();
  const corpus = state.sources.find((s) => s.url === url);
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
