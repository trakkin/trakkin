import type { ReadonlyURL } from "$app/state";
import type { Ancestor } from "#/lib/api/generated/client.ts";

export type CatalogLocation = {
  connection: string;
  library: string;
  path: Ancestor[];
  search: string;
  filter: string;
  descendants: boolean;
  entry: string;
};

export function readCatalogLocation(url: ReadonlyURL): CatalogLocation {
  const connection = url.searchParams.get("connection") ?? "";
  const library = connection ? (url.searchParams.get("library") ?? "") : "";
  let path: Ancestor[] = [];
  if (library) {
    try {
      const parsed: unknown = JSON.parse(url.searchParams.get("path") ?? "[]");
      if (Array.isArray(parsed) && parsed.every(validPart)) {
        path = parsed.map(({ key, title }) => ({ key, title }));
      }
    } catch {}
  }
  return {
    connection,
    library,
    path,
    search: library ? (url.searchParams.get("q") ?? "") : "",
    filter: library ? (url.searchParams.get("filter") ?? "") : "",
    descendants: !!library && url.searchParams.get("scope") === "descendants",
    entry: library ? (url.searchParams.get("entry") ?? "") : "",
  };
}

function validPart(part: unknown): part is Ancestor {
  return (
    !!part &&
    typeof part === "object" &&
    "key" in part &&
    typeof part.key === "string" &&
    part.key.length > 0 &&
    "title" in part &&
    typeof part.title === "string"
  );
}

export function catalogUrl(current: ReadonlyURL, location: CatalogLocation): URL {
  const url = new URL(current.href);
  const values = {
    connection: location.connection,
    library: location.library,
    path: location.path.length ? JSON.stringify(location.path) : "",
    q: location.search,
    filter: location.filter,
    scope: location.descendants ? "descendants" : "",
    entry: location.entry,
  };
  for (const [key, value] of Object.entries(values)) {
    if (value) url.searchParams.set(key, value);
    else url.searchParams.delete(key);
  }
  return url;
}
