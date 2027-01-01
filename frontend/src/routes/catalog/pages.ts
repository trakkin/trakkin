import type { CatalogPage } from "#/lib/api/generated/client.ts";
import { maxCatalogLimit } from "#/routes/catalog/page-layout.ts";

export type CatalogWindow = CatalogPage & { start: number; limit: number };
type FetchPage = (limit: number, cursor?: string) => Promise<CatalogPage>;

export class CatalogPages {
  #cursors = new Map<number, string>();

  async read(start: number, limit: number, fetch: FetchPage, signal: AbortSignal): Promise<CatalogWindow> {
    let offset = start;
    if (start && !this.#cursors.has(start)) {
      offset = 0;
      for (const position of this.#cursors.keys()) {
        if (position < start && position > offset) offset = position;
      }
    }

    while (offset < start) {
      const page = await fetch(Math.min(maxCatalogLimit, start - offset), this.#cursors.get(offset));
      signal.throwIfAborted();
      if (!page.nextCursor || !page.entries.length) return { ...page, start: offset, limit };
      offset += page.entries.length;
      this.#cursors.set(offset, page.nextCursor);
    }
    const page = await fetch(limit, this.#cursors.get(start));
    signal.throwIfAborted();
    if (page.nextCursor) this.#cursors.set(start + page.entries.length, page.nextCursor);
    return { ...page, start, limit };
  }
}
