import { resolve } from "$app/paths";
import { preference } from "@trakkin/svelte/preferences";

export type CatalogViewMode = "grid" | "list";

export function isCatalogViewMode(value: unknown): value is CatalogViewMode {
  return value === "grid" || value === "list";
}

export const catalogViewPreference = preference({
  storage: "localStorage",
  base: resolve("/"),
  name: "catalog-view",
  valid: isCatalogViewMode,
});
