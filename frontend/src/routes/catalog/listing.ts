import type { ArtworkImage } from "@trakkin/svelte";
import { countLabel, joined, sentenceLabel } from "@trakkin/svelte/format";
import type { CatalogEntry } from "#/lib/api/catalog.ts";
import type { SourceDirectoryEntry } from "#/lib/api/source-directory.ts";
import { iconImages } from "#/lib/presentation/artwork.ts";
import { connectionStatuses, connectionSummary } from "#/lib/presentation/connections.ts";
import { trackingSummary } from "#/routes/catalog/catalog-state.ts";

export type CatalogRow = {
  id: string;
  name: string;
  label: string;
  typeLabel: string;
  details: string;
} & (
  | { type: "connection" | "source"; images: ArtworkImage[]; status: string; ready: boolean }
  | { type: "entry"; entry: CatalogEntry; location: string; tracking: ReturnType<typeof trackingSummary> }
);

function counts(values: string[]) {
  const result = new Map<string, number>();
  for (const value of values) result.set(value, (result.get(value) ?? 0) + 1);
  return result;
}

export function connectionRows(sources: SourceDirectoryEntry[]): CatalogRow[] {
  const connections = new Map<string, { first: SourceDirectoryEntry; accounts: Set<string>; libraries: number }>();
  for (const entry of sources) {
    const id = entry.connection.id;
    const group = connections.get(id) ?? { first: entry, accounts: new Set<string>(), libraries: 0 };
    group.libraries++;
    if (entry.source.accountDisplayName) group.accounts.add(entry.source.accountDisplayName);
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

export function sourceRows(entries: SourceDirectoryEntry[]): CatalogRow[] {
  const names = counts(entries.map(({ source }) => source.displayName));
  const accounts = counts(entries.map(({ source }) => JSON.stringify([source.displayName, source.accountDisplayName])));
  return entries.map(({ source }) => {
    const { id, displayName: name, accountDisplayName: account, icon } = source;
    const duplicate = accounts.get(JSON.stringify([name, account])) !== 1;
    return {
      type: "source",
      id,
      name,
      label:
        names.get(name) === 1 ? name : [name, account, duplicate || !account ? id : ""].filter(Boolean).join(" / "),
      typeLabel: sentenceLabel(source.kind.name),
      status: source.availability === "available" ? "Available" : "Unavailable",
      ready: source.availability === "available",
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
