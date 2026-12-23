import { goto } from "$app/navigation";
import { page } from "$app/state";

export type MappingEditorQuery = { edit: string | null };

function editorUrl(query: MappingEditorQuery | null) {
  const url = new URL(page.url.href);
  url.searchParams.delete("create");
  url.searchParams.delete("edit");
  if (query?.edit) url.searchParams.set("edit", query.edit);
  else if (query) url.searchParams.set("create", "1");
  return url;
}

export function mappingEditorQuery(): MappingEditorQuery | null {
  if (page.state.mappingEditor) return page.state.mappingEditor;
  const { searchParams } = page.url;
  if (searchParams.has("edit")) return { edit: searchParams.get("edit") };
  return searchParams.get("create") === "1" ? { edit: null } : null;
}

export function openMappingEditor(query: MappingEditorQuery) {
  void goto(editorUrl(query), { shallow: true, state: { mappingEditor: query } });
}

export function closeMappingEditor() {
  if (page.state.mappingEditor) history.back();
  else void goto(editorUrl(null), { replace: true, reset: false });
}
