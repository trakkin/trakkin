import type { Page } from "@playwright/test";
import type { ConnectionDirectoryEntry, ConnectionDiscovery, ConnectionSource } from "#/lib/api/connections.ts";
import type { FieldProfile, Profile, Scan } from "#/lib/api/generated/client.ts";
import { timestamp } from "#tests/support/app.ts";
import { providerId } from "#tests/support/providers.ts";

export const connectionId = "22222222-2222-2222-2222-222222222222";
export const libraryId = "33333333-3333-3333-3333-333333333333";

export function library(overrides: Partial<ConnectionSource> = {}): ConnectionSource {
  return {
    id: libraryId,
    included: true,
    accountId: "55555555-5555-5555-5555-555555555555",
    accountDisplayName: "Alex",
    displayName: "Fixture Catalog",
    kind: { namespace: "fixture", name: "media" },
    availability: "available",
    icon: null,
    ...overrides,
  };
}

export function connection(overrides: Partial<ConnectionDirectoryEntry> = {}): ConnectionDirectoryEntry {
  return {
    id: connectionId,
    providerId: providerId,
    displayName: "Fixture account",
    status: "ready",
    checks: { follow: true, timer: "0 0 * * *" },
    createdAt: timestamp,
    updatedAt: timestamp,
    icon: null,
    providerIcon: null,
    sources: [library()],
    ...overrides,
  };
}

export function profile(fields: FieldProfile[] = [], overrides: Partial<Profile> = {}): Profile {
  return {
    capabilityProfiles: [{ id: "playable", fields, appendHistory: false, creatable: false, removable: false }],
    callbacks: false,
    firstWatchOnly: false,
    listEvents: false,
    lookupNamespaces: [],
    maximumWrites: 5,
    writeEvents: false,
    ...overrides,
  };
}

export function discovery(overrides: Partial<ConnectionDiscovery> = {}): ConnectionDiscovery {
  return {
    id: "99999999-9999-4999-8999-999999999999",
    connectionId,
    status: "succeeded",
    terminal: true,
    cancelRequested: false,
    createdAt: Date.parse(timestamp),
    ...overrides,
  };
}

export function scan(overrides: Partial<Scan> = {}): Scan {
  return { id: "scan", sourceId: libraryId, status: "complete", itemCount: 1, ...overrides };
}

export async function openConnection(page: Page, tab?: string | RegExp) {
  await page.goto("/integrations/connections");
  await page.getByRole("button", { name: "Expand Fixture account" }).first().click();
  if (tab) await page.getByRole("tab", { name: tab }).click();
}
