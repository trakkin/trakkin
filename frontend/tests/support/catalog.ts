import type { Artwork, Entry, Page } from "#/lib/api/generated/client.ts";
import { connectionId, libraryId } from "#tests/support/connections.ts";

export const libraryPage = `/catalog?connection=${connectionId}&source=${libraryId}`;
export const noArtwork: Artwork = { portrait: null, landscape: null, square: null };

export function catalogEntry(title: string, key: string, hasChildren = false, artwork = noArtwork): Entry {
  return {
    hasChildren,
    ancestors: [],
    item: {
      key,
      title,
      capabilityProfile: hasChildren ? "container" : "playable",
      artwork,
      metadata: {},
      addresses: [{ kind: "reference", reference: `dev.trakkin.fixture://${key}` }],
      alternates: [],
      extents: [],
      order: [1],
      state: { tracked: true, fields: [] },
    },
  };
}

export function catalogPage(entries: Entry[]): Page {
  return { entries, nextCursor: null };
}
