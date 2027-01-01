import type {
  ProviderInstallationResponse,
  ProviderResponse as Provider,
  ProviderReleaseInspectionResponse as ProviderReleaseInspection,
  ProviderSourceResponse as ProviderSource,
} from "#/lib/api/generated/client.ts";
import { timestamp } from "#tests/support/legacy.ts";

export const communitySourceId = "00000000-0000-0000-0000-000000000001";
export const exampleSourceId = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
export const providerId = `${communitySourceId}/dev.trakkin.fixture`;
export const inspectedIndexDigest = `sha256:${"c".repeat(64)}`;

export const communitySource: ProviderSource = {
  checks: { enabled: true, intervalMinutes: 360 },
  id: communitySourceId,
  publisher: null,
  repositoryUrl: "https://registry.example/trakkin/providers",
  availableProviders: [{ providerId, versions: ["1.1.0", "1.0.0"] }],
  trustedAt: timestamp,
  revokedAt: null,
  lastCheckedAt: timestamp,
  lastError: null,
};

export function installation(overrides: Partial<ProviderInstallationResponse> = {}): ProviderInstallationResponse {
  return {
    version: "1.0.0",
    indexDigest: `sha256:${"a".repeat(64)}`,
    publisher: null,
    automatic: false,
    installedAt: timestamp,
    ...overrides,
  };
}

export function provider(overrides: Partial<Provider> = {}): Provider {
  return {
    providerId,
    sourceId: communitySourceId,
    name: "Fixture provider",
    description: "Deterministic provider",
    icon: null,
    version: "1.0.0",
    platform: "linux/amd64",
    indexDigest: `sha256:${"a".repeat(64)}`,
    binaryDigest: `sha256:${"b".repeat(64)}`,
    updatePolicy: "manual",
    availableUpdate: null,
    lastUpdateError: null,
    installedAt: timestamp,
    updatedAt: timestamp,
    ...overrides,
  };
}

export function inspection(overrides: Partial<ProviderReleaseInspection> = {}): ProviderReleaseInspection {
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
    indexDigest: inspectedIndexDigest,
    manifestDigest: `sha256:${"d".repeat(64)}`,
    metadataDigest: `sha256:${"e".repeat(64)}`,
    binaryDigest: `sha256:${"f".repeat(64)}`,
    binarySize: 1_500_000,
    ...overrides,
  };
}
