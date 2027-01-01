import { resolve } from "$app/paths";
import { filterBy } from "@trakkin/svelte/filters";

export function catalogHref(connectionId: string, libraryId?: string, itemKey?: string | null) {
  const params = new URLSearchParams({ connection: connectionId });
  if (libraryId) params.set("library", libraryId);
  if (itemKey) {
    params.set("scope", "descendants");
    params.set("filter", filterBy("key", "eq", itemKey));
    params.set("entry", itemKey);
  }
  return resolve(`catalog?${params}`);
}

/** Links to every mapping that matches, in the catalog or not. */
export function mappingHref(filters: { endpoint?: string; source?: string }, create = false) {
  const params = new URLSearchParams({ ...filters, catalog: "false", ...(create && { create: "1" }) });
  return resolve(`mappings?${params}`);
}

export function runHref(id: string) {
  return resolve(`synchronization?${new URLSearchParams({ run: id })}`);
}

export function newConnectionHref(providerId: string) {
  return resolve(`integrations/connections?${new URLSearchParams({ create: "1", provider: providerId })}`);
}
