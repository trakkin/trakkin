import { goto, pushState } from "$app/navigation";
import { page } from "$app/state";

export type MappingEditorQuery = { edit: string | null };

function editorUrl(url: URL, query: MappingEditorQuery | null) {
  const next = new URL(url);
  next.searchParams.delete("create");
  next.searchParams.delete("edit");
  if (query?.edit) next.searchParams.set("edit", query.edit);
  else if (query) next.searchParams.set("create", "1");
  return next;
}

export function mappingEditorQuery(): MappingEditorQuery | null {
  if (page.state.mappingEditor) return page.state.mappingEditor;
  const { searchParams } = page.url;
  if (searchParams.has("edit")) return { edit: searchParams.get("edit") };
  return searchParams.get("create") === "1" ? { edit: null } : null;
}

export function openMappingEditor(query: MappingEditorQuery) {
  pushState(editorUrl(page.url, query), { mappingEditor: query });
}

export function closeMappingEditor() {
  if (page.state.mappingEditor) history.back();
  else void goto(editorUrl(page.url, null), { replaceState: true, keepFocus: true, noScroll: true });
}
