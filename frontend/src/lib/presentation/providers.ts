import type { ProviderResponse, ProviderSourceResponse } from "$/lib/api/generated/client";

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
