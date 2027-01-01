import type { ArtworkImage } from "@trakkin/svelte";
import { countLabel, joined, sentenceLabel } from "@trakkin/svelte/format";
import type { CatalogEntry } from "#/lib/api/generated/client.ts";
import type { LibraryDirectoryEntry } from "#/lib/api/library-directory.ts";
import { iconImages } from "#/lib/presentation/artwork.ts";
import { connectionStatuses, connectionSummary } from "#/lib/presentation/connections.ts";
import { trackingSummary } from "#/routes/catalog/state.ts";

export type CatalogRow = {
  id: string;
  name: string;
  label: string;
  typeLabel: string;
  details: string;
} & (
  | { type: "connection" | "library"; images: ArtworkImage[]; status: string; ready: boolean }
  | { type: "entry"; entry: CatalogEntry; location: string; tracking: ReturnType<typeof trackingSummary> }
);

function counts(values: string[]) {
  const result = new Map<string, number>();
  for (const value of values) result.set(value, (result.get(value) ?? 0) + 1);
  return result;
}

export function connectionRows(libraries: LibraryDirectoryEntry[]): CatalogRow[] {
  const connections = new Map<string, { first: LibraryDirectoryEntry; accounts: Set<string>; libraries: number }>();
  for (const entry of libraries) {
    const id = entry.connection.id;
    const group = connections.get(id) ?? { first: entry, accounts: new Set<string>(), libraries: 0 };
    group.libraries++;
    if (entry.library.accountDisplayName) group.accounts.add(entry.library.accountDisplayName);
    connections.set(id, group);
  }
  const groups = [...connections.values()];
  const names = counts(groups.map(({ first }) => first.connection.displayName.trim().toLowerCase()));
  return groups.map(({ first, accounts, libraries }) => {
    const { id, displayName: name, icon, providerIcon } = first.connection;
    const details = connectionSummary(first.connection, first.providerName, ...accounts);
    return {
      type: "connection",
      id,
      name,
      details,
      typeLabel: countLabel(libraries, "library", "libraries"),
      status: connectionStatuses[first.connection.status].label,
      ready: first.connection.status === "ready",
      label: names.get(name.trim().toLowerCase()) === 1 ? name : `${name} (${joined(details, id)})`,
      images: iconImages(icon, providerIcon),
    };
  });
}

export function libraryRows(entries: LibraryDirectoryEntry[]): CatalogRow[] {
  const names = counts(entries.map(({ library }) => library.displayName));
  const accounts = counts(
    entries.map(({ library }) => JSON.stringify([library.displayName, library.accountDisplayName])),
  );
  return entries.map(({ library }) => {
    const { id, displayName: name, accountDisplayName: account, icon } = library;
    const duplicate = accounts.get(JSON.stringify([name, account])) !== 1;
    return {
      type: "library",
      id,
      name,
      label:
        names.get(name) === 1 ? name : [name, account, duplicate || !account ? id : ""].filter(Boolean).join(" / "),
      typeLabel: sentenceLabel(library.kind.name),
      status: library.availability === "available" ? "Available" : "Unavailable",
      ready: library.availability === "available",
      details: account,
      images: iconImages(icon),
    };
  });
}

export function entryName({ item }: CatalogEntry) {
  return item.title.trim() || item.key;
}

export function entryRow(entry: CatalogEntry): CatalogRow {
  const name = entryName(entry);
  return {
    type: "entry",
    entry,
    id: entry.item.key,
    name,
    label: name,
    typeLabel: entry.hasChildren ? "Collection" : "Item",
    details: entry.item.key,
    tracking: trackingSummary(entry.item),
    location: entry.ancestors.map((part) => part.title).join(" / "),
  };
}
