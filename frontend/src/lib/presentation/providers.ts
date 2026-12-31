import type { ProviderResponse, ProviderSourceResponse } from "#/lib/api/generated/client.ts";

export type ProviderChoice = {
  value: string;
  name: string;
  label: string;
  installation?: { sourceId: string; version: string };
};

export function publishedId(providerId: string): string {
  return providerId.slice(providerId.indexOf("/") + 1);
}

export function providerName(provider: Pick<ProviderResponse, "name" | "providerId">): string {
  return provider.name?.trim() || publishedId(provider.providerId);
}

export function sourceLabel(source?: Pick<ProviderSourceResponse, "repositoryUrl">): string {
  const repositoryUrl = source?.repositoryUrl;
  if (!repositoryUrl) return "Source unavailable";
  try {
    const url = new URL(repositoryUrl);
    return `${url.host}${url.pathname}`.replace(/\/$/, "");
  } catch {
    return repositoryUrl;
  }
}

export function providerChoices(
  installed: readonly Pick<ProviderResponse, "providerId" | "name" | "version">[],
  sources: readonly Pick<ProviderSourceResponse, "id" | "revokedAt" | "availableProviders">[],
): ProviderChoice[] {
  const choices = new Map<string, ProviderChoice>();
  for (const provider of installed) {
    const { providerId, version } = provider;
    const name = providerName(provider);
    choices.set(providerId, { value: providerId, name, label: `${name} ${version}` });
  }
  for (const source of sources) {
    if (source.revokedAt) continue;
    for (const { providerId, versions } of source.availableProviders) {
      if (choices.has(providerId)) continue;
      const version = versions.find((version) => /^\d+\.\d+\.\d+$/.test(version));
      if (version) {
        choices.set(providerId, {
          value: providerId,
          name: publishedId(providerId),
          label: publishedId(providerId),
          installation: { sourceId: source.id, version },
        });
      }
    }
  }
  return [...choices.values()];
}
