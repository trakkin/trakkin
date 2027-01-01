import type { MappingDraft, MappingEditorSource } from "@trakkin/mapping-editor";
import { getErrorMessage } from "#/lib/api/client.ts";
import {
  checkMapping,
  listMappingEntries,
  listMappingPositions,
  type MappingEntry,
} from "#/lib/api/generated/client.ts";
import type { LibraryDirectoryEntry } from "#/lib/api/library-directory.ts";
import { artworkImages } from "#/lib/presentation/artwork.ts";
import { libraryName } from "#/lib/presentation/connections.ts";

export const mappingEditorSource: MappingEditorSource = {
  search: async (search, signal, libraryId) =>
    (await request(listMappingEntries({ search, libraryId }, { signal }))).map(editorEntry),
  positions: (reference, target, cursor, signal) =>
    request(listMappingPositions({ reference, target, cursor: cursor ?? undefined }, { signal })),
  check: async (input, signal) => {
    const checked = await request(checkMapping(input, { signal }));
    const entries = Object.entries(checked.entries).map(([key, entry]) => [key, editorEntry(entry)]);
    return { ...checked, entries: Object.fromEntries(entries) };
  },
};

export function mappingLibraries(libraries: LibraryDirectoryEntry[]) {
  return {
    label: "Library",
    items: libraries.map((entry) => ({
      value: entry.library.id,
      label: libraryName(entry),
    })),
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
  const form = { operator: "<=>" as const, left: side(reference), right: side("") };
  const { entries } = await mappingEditorSource.check({ text: "", form }, signal);
  return { text: "", form, entries };
}

function editorEntry({ artwork, ...entry }: MappingEntry) {
  return { ...entry, image: artworkImages(artwork, "portrait")[0]?.src ?? null };
}

async function request<T>(response: Promise<T>) {
  try {
    return await response;
  } catch (cause) {
    throw new Error(getErrorMessage(cause, "Couldn't load mappings."), { cause });
  }
}
