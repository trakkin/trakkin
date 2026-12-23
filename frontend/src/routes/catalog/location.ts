import type { ReadonlyURL } from "$app/state";
import type { Ancestor } from "#/lib/api/generated/client.ts";

export type CatalogLocation = {
  connection: string;
  source: string;
  path: Ancestor[];
  search: string;
  filter: string;
  descendants: boolean;
  entry: string;
};

export function readCatalogLocation(url: ReadonlyURL): CatalogLocation {
  const connection = url.searchParams.get("connection") ?? "";
  const source = connection ? (url.searchParams.get("source") ?? "") : "";
  let path: Ancestor[] = [];
  if (source) {
    try {
      const parsed: unknown = JSON.parse(url.searchParams.get("path") ?? "[]");
      if (Array.isArray(parsed) && parsed.every(validPart)) {
        path = parsed.map(({ key, title }) => ({ key, title }));
      }
    } catch {}
  }
  return {
    connection,
    source,
    path,
    search: source ? (url.searchParams.get("q") ?? "") : "",
    filter: source ? (url.searchParams.get("filter") ?? "") : "",
    descendants: Boolean(source) && url.searchParams.get("scope") === "descendants",
    entry: source ? (url.searchParams.get("entry") ?? "") : "",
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
    source: location.source,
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
