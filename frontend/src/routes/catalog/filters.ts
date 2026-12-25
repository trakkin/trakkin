import type { SearchFilter } from "@trakkin/svelte";
import type { CatalogFilter } from "#/lib/api/generated/client.ts";

export type Filter = SearchFilter<CatalogFilter>;
export type Match = "all" | "any";
export type AppliedFilters = { filters: Filter[]; match: Match };

const limits = { bytes: 4096, filters: 32, values: 100 };

function withinLimits(query: string, filters: Pick<Filter, "values">[]) {
  return (
    filters.length <= limits.filters &&
    filters.reduce((count, filter) => count + filter.values.length, 0) <= limits.values &&
    new TextEncoder().encode(query).length <= limits.bytes
  );
}

function accepts(operator: Filter["operator"], count: number) {
  switch (operator.arity) {
    case "none":
      return count === 0;
    case "one":
      return count === 1;
    case "pair":
      return count === 2;
    case "list":
      return count > 0;
  }
}

export function encodeFilters(filters: Filter[], match: Match): string {
  if (!filters.length) return "";
  const query = JSON.stringify({
    match: filters.length > 1 ? match : "all",
    filters: filters.map(({ field, operator, values }) => ({ field: field.name, op: operator.name, values })),
  });
  if (!withinLimits(query, filters)) throw new Error("Shorten your filters or remove some values.");
  return query;
}

export function decodeFilters(query: string, fields: CatalogFilter[]): AppliedFilters | null {
  if (!query) return { filters: [], match: "all" };
  try {
    const { match, filters: chips } = JSON.parse(query);
    if (!["all", "any"].includes(match) || !chips.length || !withinLimits(query, chips)) return null;
    const filters: Filter[] = [];
    for (const { field: name, op, values } of chips) {
      const field = fields.find((item) => item.name === name);
      const operator = field?.operators.find((item) => item.name === op);
      if (!field || !operator || filters.some((entry) => entry.field === field)) return null;
      if (!Array.isArray(values) || !accepts(operator, values.length)) return null;
      if (values.some((value) => typeof value !== "string" || !value.trim())) return null;
      filters.push({ field, operator, values });
    }
    return { filters, match };
  } catch {
    return null;
  }
}
