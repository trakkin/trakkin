import { resolve } from "$app/paths";
import type { ReadonlyURLSearchParams } from "$app/state";
import type { MappingDraft, MappingEditorSource } from "@trakkin/mapping-editor";
import { getErrorMessage } from "#/lib/api/client.ts";
import {
  checkMapping,
  mappingEntries,
  mappingPositions,
  type QueryMappingsParams,
} from "#/lib/api/generated/client.ts";

export type MappingFilters = Pick<QueryMappingsParams, "catalogOnly" | "endpoint" | "operator" | "search" | "source">;

export const mappingEditorSource: MappingEditorSource = {
  search: (search, signal) => request(mappingEntries({ search }, { signal })),
  positions: (reference, target, cursor, signal) =>
    request(mappingPositions({ reference, target, cursor: cursor ?? undefined }, { signal })),
  check: (input, signal) => request(checkMapping(input, { signal })),
};

export function mappingHref(reference?: string) {
  return reference ? resolve(`mappings?${new URLSearchParams({ endpoint: reference })}`) : resolve("mappings");
}

export function mappingFilters(params: ReadonlyURLSearchParams): MappingFilters {
  const operator = params.get("operator");
  return {
    catalogOnly: params.get("catalog") === "true" || undefined,
    endpoint: params.get("endpoint") || undefined,
    operator: operator === "equivalence" || operator === "implication" ? operator : undefined,
    search: params.get("q")?.trim() || undefined,
    source: params.get("source") || undefined,
  };
}

export async function mappingDraft(text: string, signal: AbortSignal): Promise<MappingDraft> {
  const { form, entries } = await request(checkMapping({ text, form: null }, { signal }));
  return { text, form, entries };
}

async function request<T>(response: Promise<T>) {
  try {
    return await response;
  } catch (cause) {
    throw new Error(getErrorMessage(cause, "Mappings are unavailable"), { cause });
  }
}
