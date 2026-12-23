import { encodeQuery, QueryBuilder, type QueryEntry } from "@sift-query/client";
import type { SearchFilter } from "@trakkin/svelte";
import type { CatalogFilter } from "#/lib/api/generated/client.ts";

export type Filter = SearchFilter<CatalogFilter>;
export type Match = "all" | "any";
export type AppliedFilters = { filters: Filter[]; match: Match };

export const fieldId = (field: CatalogFilter) => `${field.name}:${field.selector ?? ""}`;

function accepts(operator: Filter["operator"], count: number) {
  switch (operator.arity) {
    case "none":
      return count === 0;
    case "one":
      return count === 1;
    case "pair":
      return count === 2;
    case "list":
      return count > 0 && count <= 100;
  }
}

function conditionEntries({ field, operator, values }: Filter, prefix: string): QueryEntry[] {
  const name = prefix + field.name;
  if (!accepts(operator, values.length)) throw new Error(`Invalid number of values for ${field.label}.`);
  const args = field.selector ? [field.selector, ...values] : values;
  if (!args.length) return [[`${name}-op`, operator.name]];
  const operators = field.operators.map((op) => op.name);
  const query = new QueryBuilder({ fields: { [name]: { operators } } });
  return query.whereMany(name, args, operator.name).toEntries();
}

export function encodeFilters(filters: Filter[], match: Match): string {
  const grouped = filters.length > 1;
  const entries = filters.flatMap((condition, index) => conditionEntries(condition, grouped ? `f${index}.` : ""));
  if (grouped && match === "any") entries.push(["gexpr", filters.map((_, index) => `f${index}`).join("|")]);
  const query = encodeQuery(entries);
  if (query.length > 4096 || entries.length >= 128 || filters.length > 32)
    throw new Error("Shorten your filters or remove some values.");
  return query;
}

export function decodeFilters(query: string, fields: CatalogFilter[]): AppliedFilters | null {
  if (!query) return { filters: [], match: "all" };
  if (query.length > 4096) return null;
  const params = new URLSearchParams(query);
  const match = params.has("gexpr") ? "any" : "all";
  const filters: Filter[] = [];
  const keys = new Set([...params.keys()].map((key) => key.replace(/-op$/, "")));
  for (const key of keys) {
    if (key === "gexpr") continue;
    const name = key.replace(/^f\d+\./, "");
    const values = params.getAll(key);
    const field = fields.find((item) => item.name === name && (!item.selector || item.selector === values[0]));
    if (!field || filters.some((entry) => entry.field === field)) return null;
    if (field.selector) values.shift();
    const op = params.get(`${key}-op`) ?? "eq";
    const operator = field.operators.find((item) => item.name === op);
    if (!operator || !accepts(operator, values.length)) return null;
    filters.push({ field, operator, values });
  }
  try {
    const lossless = encodeFilters(filters, match) === query;
    return lossless ? { filters, match } : null;
  } catch {
    return null;
  }
}
