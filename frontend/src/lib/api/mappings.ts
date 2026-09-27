import type { QueryMappingsParams } from "$/lib/api/generated/client";
import { resolve } from "$app/paths";

export type MappingFilters = Pick<QueryMappingsParams, "catalogOnly" | "endpoint" | "operator" | "search" | "source">;

export function mappingHref(reference?: string) {
  return reference ? resolve(`/mappings?${new URLSearchParams({ endpoint: reference })}`) : resolve("/mappings");
}

export function mappingFilters(params: URLSearchParams): MappingFilters {
  const operator = params.get("operator");
  return {
    catalogOnly: params.get("catalog") === "true" || undefined,
    endpoint: params.get("endpoint") || undefined,
    operator: operator === "equivalence" || operator === "implication" ? operator : undefined,
    search: params.get("q")?.trim() || undefined,
    source: params.get("source") || undefined,
  };
}
