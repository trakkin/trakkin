import type { Entry, Page } from "$/lib/api/generated/client";

export function catalogEntry(title: string, key: string, hasChildren = false): Entry {
  return {
    hasChildren,
    ancestors: [],
    item: {
      key,
      title,
      capabilityProfile: hasChildren ? "container" : "playable",
      artwork: [],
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

export function rootCatalog() {
  return catalogPage([catalogEntry("Northstar", "media/northstar", true)]);
}
