import type {
  ProviderReleaseInspectionResponse as ProviderRelease,
  ProviderResponse as Provider,
  ProviderSourceResponse as ProviderSource,
} from "#/lib/api/generated/client.ts";
import { timestamp } from "#tests/support/app.ts";

export const providerSourceId = "88888888-8888-4888-8888-888888888888";
export const providerId = `${providerSourceId}/dev.trakkin.fixture`;
export const installedDigest = `sha256:${"a".repeat(64)}`;
export const releaseDigest = `sha256:${"c".repeat(64)}`;

export function provider(overrides: Partial<Provider> = {}): Provider {
  return {
    providerId,
    sourceId: providerSourceId,
    name: "Fixture provider",
    description: "Deterministic provider",
    icon: null,
    version: "1.0.0",
    platform: "linux/amd64",
    indexDigest: installedDigest,
    binaryDigest: `sha256:${"b".repeat(64)}`,
    updatePolicy: "manual",
    availableUpdate: null,
    lastUpdateError: null,
    installedAt: timestamp,
    updatedAt: timestamp,
    ...overrides,
  };
}

export function providerSource(overrides: Partial<ProviderSource> = {}): ProviderSource {
  return {
    id: providerSourceId,
    repositoryUrl: "https://registry.example/trakkin/providers",
    publisher: null,
    availableProviders: [{ providerId, versions: ["1.1.0", "1.0.0"] }],
    checks: { enabled: true, intervalMinutes: 360 },
    trustedAt: timestamp,
    revokedAt: null,
    lastCheckedAt: timestamp,
    lastError: null,
    ...overrides,
  };
}

export function providerRelease(overrides: Partial<ProviderRelease> = {}): ProviderRelease {
  return {
    providerId,
    version: "1.0.0",
    name: "Fixture provider",
    description: "Deterministic provider",
    icon: null,
    repositoryUrl: "https://github.com/trakkin/trakkin",
    homepageUrl: "https://trakkin.dev",
    documentationUrl: null,
    license: "Apache-2.0",
    maintainer: { name: "Trakkin", email: null, url: "https://trakkin.dev" },
    distributor: "Trakkin",
    publishedAt: timestamp,
    revision: "0123456789abcdef",
    platforms: ["linux/amd64", "linux/arm64"],
    protocol: "^1.0",
    compatibility: "compatible",
    platform: "linux/amd64",
    indexDigest: releaseDigest,
    manifestDigest: `sha256:${"d".repeat(64)}`,
    metadataDigest: `sha256:${"e".repeat(64)}`,
    binaryDigest: `sha256:${"f".repeat(64)}`,
    binarySize: 1_500_000,
    ...overrides,
  };
}
