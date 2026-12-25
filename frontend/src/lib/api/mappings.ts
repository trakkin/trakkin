import { resolve } from "$app/paths";
import type { ReadonlyURLSearchParams } from "$app/state";
import type { MappingDraft, MappingEditorSource } from "@trakkin/mapping-editor";
import { getErrorMessage } from "#/lib/api/client.ts";
import {
  checkMapping,
  mappingEntries,
  mappingPositions,
  type MappingEntry,
  type QueryMappingsParams,
} from "#/lib/api/generated/client.ts";
import { loadSourceDirectory } from "#/lib/api/source-directory.ts";
import { artworkImages } from "#/lib/presentation/artwork.ts";

export type MappingFilters = Pick<QueryMappingsParams, "catalogOnly" | "endpoint" | "operator" | "search" | "source">;

export const mappingEditorSource: MappingEditorSource = {
  search: async (search, signal, sourceId) =>
    (await request(mappingEntries({ search, sourceId }, { signal }))).map(editorEntry),
  positions: (reference, target, cursor, signal) =>
    request(mappingPositions({ reference, target, cursor: cursor ?? undefined }, { signal })),
  check: async (input, signal) => {
    const checked = await request(checkMapping(input, { signal }));
    const entries = Object.entries(checked.entries).map(([key, entry]) => [key, editorEntry(entry)]);
    return { ...checked, entries: Object.fromEntries(entries) };
  },
};

export async function mappingLibraries(signal: AbortSignal): Promise<MappingEditorSource["sources"]> {
  const { sources } = await loadSourceDirectory(signal);
  return {
    label: "Library",
    all: "All libraries",
    items: sources.map(({ connection, source }) => ({
      value: source.id,
      label: `${source.displayName} \u00b7 ${connection.displayName}`,
    })),
  };
}

/** Links to every mapping that matches, in the catalog or not. */
export function mappingHref(filters: { endpoint?: string; source?: string }, create = false) {
  const query = new URLSearchParams({ ...filters, catalog: "false", ...(create && { create: "1" }) });
  return resolve(`mappings?${query}`);
}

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

export async function mappingDraft(text: string, signal: AbortSignal): Promise<MappingDraft> {
  const { form, entries } = await mappingEditorSource.check({ text, form: null }, signal);
  return { text, form, entries };
}

export async function mappingDraftFrom(reference: string, signal: AbortSignal): Promise<MappingDraft> {
  const side = (entry: string) => ({
    mode: "single" as const,
    selections: [{ reference: entry, target: "", predicates: [], start: "", end: "", weight: "" }],
  });
  const form = { operator: "<=>" as const, left: side(reference), right: side(reference) };
  const { entries } = await mappingEditorSource.check({ text: "", form }, signal);
  return { text: "", form: { ...form, right: side("") }, entries };
}

function editorEntry({ artwork, ...entry }: MappingEntry) {
  return { ...entry, image: artworkImages(artwork, "portrait")[0]?.src ?? null };
}

async function request<T>(response: Promise<T>) {
  try {
    return await response;
  } catch (cause) {
    throw new Error(getErrorMessage(cause, "Mappings are unavailable"), { cause });
  }
}
