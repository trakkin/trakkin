import type { BrowserContext, Page, Route } from "@playwright/test";
import type { InstanceSettings, Session } from "#/lib/api/generated/client.ts";
import { checked, localSource, mappingPage, sourceList, state } from "#tests/support/mappings.ts";
import { provider } from "#tests/support/providers.ts";

type Call = {
  body: any;
  headers: Record<string, string>;
  params: string[];
  query: URLSearchParams;
};
type Answer = ((call: Call) => unknown) | object | string | number | boolean | null | undefined;
type Routes = Record<string, Answer>;

class Reply {
  constructor(readonly response: NonNullable<Parameters<Route["fulfill"]>[0]>) {}
}

export const administrator = { id: "00000000-0000-0000-0000-000000000001", name: "Alex", admin: true };

export function session(overrides: Partial<Session> = {}): Session {
  return {
    user: administrator,
    setupRequired: false,
    authenticationDisabled: false,
    canDisableAuthentication: false,
    password: true,
    oidc: false,
    ...overrides,
  };
}

export function instanceSettings(overrides: Partial<InstanceSettings> = {}): InstanceSettings {
  const options = {
    PASSWORD_ENABLED: "true",
    OIDC_ALLOW_REGISTRATION: "true",
    SESSION_LIFETIME: "24h",
    IDLE_TIMEOUT: "never",
    UPDATE_CHECKS_ENABLED: "true",
    UPDATE_CHECK_INTERVAL: "24h",
    RECOVERY_RETENTION_DAYS: "30",
  };
  return {
    activeBindAddress: "127.0.0.1:8725",
    bindAddress: "127.0.0.1:8725",
    bindAddressManaged: true,
    defaultBindAddress: "127.0.0.1:8725",
    activePublicUrl: null,
    publicUrl: null,
    publicUrlManaged: false,
    publicUrlRequired: false,
    authManaged: false,
    embedded: true,
    options: Object.entries(options).map(([key, value]) => ({
      variable: `TRAKKIN_APP_${key}`,
      value,
      defaultValue: value,
      source: "default",
    })),
    ...overrides,
  };
}

const defaults: Routes = {
  "GET /activity": { events: [], nextCursor: null },
  "GET /admin/audit": [],
  "GET /auth/session": session(),
  "GET /connections": [],
  "GET /connections/*/discovery": null,
  "GET /connections/*/inspection": {
    fields: [],
    settings: [],
    configuredSecretKeys: [],
    fieldProblems: [],
    authenticationMethods: [],
  },
  "GET /connections/*/sources": [],
  "GET /logs": { entries: [], hasMoreBefore: false, hasMoreAfter: false },
  "GET /logs/stream": reply({ contentType: "text/event-stream", body: ":ping\n\n" }),
  "GET /mappings": mappingPage([]),
  "GET /mappings/entries": [],
  "GET /mappings/sources": sourceList([localSource]),
  "GET /mappings/state": state([]),
  "POST /mappings/check": ({ body }) => checked(body),
  "GET /notifications": [],
  "GET /provider-sources": [],
  "GET /providers": [provider()],
  "GET /settings/instance": instanceSettings(),
  "GET /settings/sign-in": { ownerLinked: false, hasPassword: true, managed: false, hasSecret: false },
  "GET /sources/*/items/filters": [
    {
      group: "identifiers",
      name: "key",
      label: "Item key",
      valueType: "text",
      options: [],
      operators: [{ name: "eq", label: "is", arity: "one" }],
    },
  ],
  "GET /sources/*/items/*/artwork/*": apiError(404, "image_not_found", "Image not found"),
  "GET /sources/*/items/*/events": { events: [], nextCursor: null },
  "GET /sources/*/items/*/locks": [],
  "GET /sources/*/profile": {
    callbacks: false,
    capabilityProfiles: [],
    listEvents: false,
    maximumWrites: 0,
    lookupNamespaces: [],
    writeEvents: false,
    firstWatchOnly: false,
  },
  "GET /sources/*/scans/latest": null,
  "GET /sync/findings": { groups: [], nextCursor: null },
  "GET /sync/policies": [],
  "GET /sync/runs": { runs: [], nextCursor: null },
};

/**
 * Answers the API from a table of routes such as `"GET /connections/*"`, where `*` stands for one path segment.
 * An answer is a JSON value, a `reply()`, or a function that returns either. `undefined` means no content.
 * The first match wins, and the routes of a test come before the defaults.
 */
export async function mockApi(target: Page | BrowserContext, routes: Routes = {}) {
  await target.route("**/api/v1/**", async (route) => {
    const request = route.request();
    const { pathname, searchParams } = new URL(request.url());
    const path = `${request.method()} ${pathname.replace("/api/v1", "")}`;
    for (const [pattern, answer] of [...Object.entries(routes), ...Object.entries(defaults)]) {
      const match = new RegExp(`^${pattern.replaceAll("*", "([^/]+)")}$`).exec(path);
      if (!match) continue;
      const call: Call = {
        body: request.postDataJSON(),
        headers: request.headers(),
        params: match.slice(1).map(decodeURIComponent),
        query: searchParams,
      };
      const value = typeof answer === "function" ? await answer(call) : answer;
      if (value instanceof Reply) return route.fulfill(value.response);
      return route.fulfill(value === undefined ? { status: 204 } : { json: value });
    }
    throw new Error(`Unexpected API request: ${path}`);
  });
}

export function reply(response: Reply["response"]) {
  return new Reply(response);
}

export function apiError(status: number, code: string, message: string) {
  return reply({ status, json: { code, message, fieldProblems: [] } });
}
