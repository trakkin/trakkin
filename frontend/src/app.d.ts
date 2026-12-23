import type { DndZoneAttributes } from "svelte-dnd-action";
import type { MappingEditorQuery } from "#/lib/state/mapping-editor.ts";

declare global {
  namespace App {
    interface PageState {
      mappingEditor?: MappingEditorQuery;
    }
  }
}

declare module "svelte/elements" {
  interface HTMLAttributes<T> extends Pick<DndZoneAttributes<any>, "onconsider" | "onfinalize"> {}
}

export {};
