import type { ArtworkImage } from "@trakkin/svelte";
import { catalogArtwork, type CatalogEntry } from "#/lib/api/catalog.ts";
import type { SourceDirectoryEntry } from "#/lib/api/source-directory.ts";
import { artworkImages } from "#/lib/presentation/artwork.ts";
import { connectionSummary, sourceSummary } from "#/lib/presentation/connections.ts";

export type CatalogRow = {
  id: string;
  name: string;
  label: string;
  typeLabel: string;
  details: string;
  images: ArtworkImage[];
} & ({ type: "connection" | "source" } | { type: "entry"; entry: CatalogEntry; location: string });

function counts(values: string[]) {
  const result = new Map<string, number>();
  for (const value of values) result.set(value, (result.get(value) ?? 0) + 1);
  return result;
}

export function connectionRows(sources: SourceDirectoryEntry[]): CatalogRow[] {
  const connections = new Map<string, { first: SourceDirectoryEntry; accounts: Set<string> }>();
  for (const entry of sources) {
    const id = entry.connection.id;
    const group = connections.get(id) ?? { first: entry, accounts: new Set<string>() };
    if (entry.source.accountDisplayName) group.accounts.add(entry.source.accountDisplayName);
    connections.set(id, group);
  }
  const groups = [...connections.values()];
  const names = counts(groups.map(({ first }) => first.connection.displayName.trim().toLowerCase()));
  return groups.map(({ first, accounts }) => {
    const { id, displayName: name } = first.connection;
    const details = connectionSummary(first.connection, first.providerName, ...accounts);
    return {
      type: "connection",
      id,
      name,
      details,
      typeLabel: "Connection",
      label:
        names.get(name.trim().toLowerCase()) === 1
          ? name
          : `${name} (${[details, id].filter(Boolean).join(" \u00b7 ")})`,
      images: artworkImages(first.source.connectionArtwork, "icon"),
    };
  });
}

export function sourceRows(entries: SourceDirectoryEntry[]): CatalogRow[] {
  const names = counts(entries.map(({ source }) => source.displayName));
  const accounts = counts(entries.map(({ source }) => JSON.stringify([source.displayName, source.accountDisplayName])));
  return entries.map(({ source }) => {
    const { id, displayName: name, accountDisplayName: account } = source;
    const duplicate = accounts.get(JSON.stringify([name, account])) !== 1;
    return {
      type: "source",
      id,
      name,
      label:
        names.get(name) === 1 ? name : [name, account, duplicate || !account ? id : ""].filter(Boolean).join(" / "),
      typeLabel: source.kind.name,
      details: sourceSummary(source),
      images: [],
    };
  });
}

export function entryName({ item }: CatalogEntry) {
  return item.title.trim() || item.key;
}

export function entryRow(entry: CatalogEntry, sourceId: string): CatalogRow {
  const name = entryName(entry);
  return {
    type: "entry",
    entry,
    id: entry.item.key,
    name,
    label: name,
    typeLabel: entry.hasChildren ? "Collection" : "Item",
    details: entry.item.key,
    location: entry.ancestors.map((part) => part.title).join(" / "),
    images: artworkImages(catalogArtwork(sourceId, entry.item)),
  };
}
