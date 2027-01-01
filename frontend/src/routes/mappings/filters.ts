import type { ReadonlyURLSearchParams } from "$app/state";
import type { QueryMappingsParams } from "#/lib/api/generated/client.ts";

export type MappingFilters = Pick<QueryMappingsParams, "catalogOnly" | "endpoint" | "operator" | "search" | "source">;

export function mappingFilters(params: ReadonlyURLSearchParams): MappingFilters {
  const operator = params.get("operator");
  return {
    catalogOnly: params.get("catalog") !== "false" || undefined,
    endpoint: params.get("endpoint") || undefined,
    operator: operator === "equivalence" || operator === "implication" ? operator : undefined,
    search: params.get("q")?.trim() || undefined,
    source: params.get("source") || undefined,
  };
}
