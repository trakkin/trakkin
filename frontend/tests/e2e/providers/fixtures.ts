import type {
  ProviderResponse as Provider,
  ProviderSourceResponse as ProviderSource,
} from "$/lib/api/generated/client";
import { timestamp } from "$tests/support/api";

export const communitySourceId = "00000000-0000-0000-0000-000000000001";
export const exampleSourceId = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
export const providerId = `${communitySourceId}/dev.trakkin.fixture`;

export const communitySource: ProviderSource = {
  id: communitySourceId,
  repositoryUrl: "https://registry.example/trakkin/providers",
  availableProviders: [{ providerId, versions: ["1.1.0", "1.0.0"] }],
  trustedAt: timestamp,
  revokedAt: null,
  lastCheckedAt: timestamp,
  lastError: null,
};

export function provider(overrides: Partial<Provider> = {}): Provider {
  return {
    providerId,
    sourceId: communitySourceId,
    name: "Fixture provider",
    description: "Deterministic provider",
    version: "1.0.0",
    platform: "linux/amd64",
    indexDigest: `sha256:${"a".repeat(64)}`,
    binaryDigest: `sha256:${"b".repeat(64)}`,
    installedAt: timestamp,
    ...overrides,
  };
}
