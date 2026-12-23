import type { Page, Route } from "@playwright/test";
import type { ConnectionDiscovery } from "#/lib/api/connections.ts";
import type {
  ConnectionResponse,
  InstanceSettings,
  MappingSourceResponse as MappingSource,
  ProviderResponse,
  Scan,
} from "#/lib/api/generated/client.ts";

const providerSourceId = "88888888-8888-4888-8888-888888888888";

export const administrator = { id: "00000000-0000-0000-0000-000000000001", name: "Alex", admin: true };
export const connectionId = "22222222-2222-2222-2222-222222222222";
export const sourceId = "33333333-3333-3333-3333-333333333333";
export const runId = "44444444-4444-4444-4444-444444444444";
export const discoveryId = "99999999-9999-4999-8999-999999999999";
export const authenticationId = "77777777-7777-7777-7777-777777777777";
export const timestamp = "2030-01-02T03:04:05Z";
export const localMappingSource = {
  id: "local",
  priority: 0,
  displayName: "Local",
  kind: "local" as const,
  enabled: true,
  url: null,
  branch: null,
  intervalMinutes: null,
  cachedRecords: "2",
  revision: "a".repeat(40),
  lastCheckedAt: null,
  checkStartedAt: null,
  lastSuccessfulCheckAt: null,
  lastUpdatedAt: null,
  nextCheckAt: null,
  consecutiveFailures: 0,
  lastError: null,
} satisfies MappingSource;
export const activeFixtureProvider = {
  providerId: `${providerSourceId}/dev.trakkin.fixture`,
  sourceId: providerSourceId,
  name: "Fixture",
  description: "Deterministic provider",
  version: "1.0.0",
  platform: "linux/amd64",
  indexDigest: `sha256:${"a".repeat(64)}`,
  binaryDigest: `sha256:${"b".repeat(64)}`,
  updatePolicy: "manual" as const,
  availableUpdate: null,
  lastUpdateError: null,
  installedAt: timestamp,
  updatedAt: timestamp,
} satisfies ProviderResponse;

export const connection = {
  id: connectionId,
  providerId: activeFixtureProvider.providerId,
  displayName: "Fixture account",
  status: "ready",
  createdAt: timestamp,
  updatedAt: timestamp,
} satisfies ConnectionResponse;

export const source = {
  id: sourceId,
  included: true,
  accountId: "55555555-5555-5555-5555-555555555555",
  accountDisplayName: "Alex",
  displayName: "Fixture Catalog",
  kind: { namespace: "fixture", name: "media" },
  availability: "available",
  capabilityRevision: "1",
  artwork: [],
  connectionArtwork: [],
};

export const configuration: InstanceSettings = {
  activeBindAddress: "127.0.0.1:8725",
  bindAddress: "127.0.0.1:8725",
  bindAddressManaged: true,
  defaultBindAddress: "127.0.0.1:8725",
  publicUrlManaged: false,
  publicUrlRequired: false,
  authManaged: false,
  embedded: true,
  backupsAvailable: true,
  options: Object.entries({
    PASSWORD_ENABLED: "true",
    OIDC_ALLOW_REGISTRATION: "true",
    SESSION_LIFETIME: "24h",
    IDLE_TIMEOUT: "never",
    UPDATE_CHECKS_ENABLED: "true",
    UPDATE_CHECK_INTERVAL: "24h",
    RECOVERY_RETENTION_DAYS: "30",
    BACKUP_ENABLED: "false",
    BACKUP_SCHEDULE: "0 3 * * *",
    BACKUP_DESTINATION: "",
    BACKUP_RETENTION_COUNT: "7",
    BACKUP_RETENTION_DAYS: "30",
    BACKUP_RECIPIENT: "",
  }).map(([key, value]) => ({ variable: `TRAKKIN_APP_${key}`, value, defaultValue: value, source: "default" })),
};

export async function mockApi(page: Page, handler: (route: Route) => Promise<unknown>) {
  await page.route("**/api/v1/**", handler);
}

export async function json(route: Route, body: unknown, status = 200) {
  await route.fulfill({ status, contentType: "application/json", body: JSON.stringify(body) });
}

export async function fallback(route: Route) {
  const request = route.request();
  const url = new URL(request.url());
  if (request.method() !== "GET") throw new Error(`Unexpected mutation: ${request.method()} ${url.pathname}`);
  if (url.pathname === "/api/v1/settings/instance") return json(route, configuration);
  if (url.pathname === "/api/v1/settings/sign-in")
    return json(route, { ownerLinked: false, hasPassword: true, managed: false, hasSecret: false });
  if (url.pathname === "/api/v1/admin/backups" || url.pathname === "/api/v1/admin/audit") return json(route, []);
  if (url.pathname === "/api/v1/auth/session")
    return json(route, {
      user: administrator,
      setupRequired: false,
      authenticationDisabled: false,
      canDisableAuthentication: false,
      password: true,
      oidc: false,
    });
  if (url.pathname === "/api/v1/notifications" || url.pathname === "/api/v1/connections") return json(route, []);
  if (url.pathname === "/api/v1/mappings")
    return json(route, { fingerprint: "e".repeat(64), items: [], nextCursor: null });
  if (url.pathname === "/api/v1/mappings/entries") return json(route, []);
  if (/^\/api\/v1\/sources\/[^/]+\/items\/filters$/.test(url.pathname))
    return json(route, [
      {
        group: "identifiers",
        name: "key",
        label: "Item key",
        valueType: "text",
        options: [],
        operators: [{ name: "eq", label: "is", arity: "one" }],
      },
    ]);
  if (/^\/api\/v1\/sources\/[^/]+\/items\/[^/]+\/artwork\/[^/]+\/[^/]+$/.test(url.pathname))
    return apiError(route, 404, "not_found", "Artwork not available");
  if (/^\/api\/v1\/sources\/[^/]+\/profile$/.test(url.pathname))
    return json(route, {
      callbacks: false,
      capabilityProfiles: [],
      listEvents: false,
      maximumWrites: 0,
      lookupNamespaces: [],
      watch: false,
      writeEvents: false,
    });
  if (url.pathname === "/api/v1/activity") return json(route, { events: [], nextCursor: null });
  if (url.pathname === "/api/v1/provider-sources") return json(route, []);
  if (/^\/api\/v1\/connections\/[^/]+\/discovery$/.test(url.pathname)) return json(route, null);
  if (url.pathname === "/api/v1/sync/runs") return json(route, { runs: [], nextCursor: null });
  if (url.pathname === "/api/v1/sync/findings") return json(route, { groups: [], nextCursor: null });
  if (url.pathname === "/api/v1/sync/policies" || /^\/api\/v1\/sources\/[^/]+\/items\/[^/]+\/locks$/.test(url.pathname))
    return json(route, []);
  if (/^\/api\/v1\/sources\/[^/]+\/scans\/latest$/.test(url.pathname)) return json(route, null);
  if (url.pathname === "/api/v1/mappings/sources") {
    return json(route, { fingerprint: "e".repeat(64), sources: [localMappingSource] });
  }
  if (url.pathname === "/api/v1/providers") {
    return json(route, [activeFixtureProvider]);
  }
  throw new Error(`Unexpected API request: ${request.method()} ${url.pathname}`);
}

export async function apiError(route: Route, status: number, code: string, message: string) {
  await json(route, { code, message, fieldProblems: [] }, status);
}

export function refreshScan(status: Scan["status"] = "complete", nativeSource = sourceId): Scan {
  return { id: runId, sourceId: nativeSource, status, itemCount: status === "complete" ? 1 : 0 };
}

export function discovery(status: ConnectionDiscovery["status"], terminal: boolean): ConnectionDiscovery {
  return {
    id: discoveryId,
    connectionId,
    status,
    terminal,
    cancelRequested: false,
    createdAt: Date.parse(timestamp),
    startedAt: terminal ? Date.parse(timestamp) : null,
    finishedAt: terminal ? Date.parse(timestamp) : null,
    error: null,
  };
}
