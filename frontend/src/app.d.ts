import type { MappingEditorQuery } from "$/lib/state/mapping-editor";

declare global {
  namespace App {
    interface PageState {
      mappingEditor?: MappingEditorQuery;
    }
  }
}

export {};
