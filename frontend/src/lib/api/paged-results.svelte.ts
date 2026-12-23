import { getAbortSignal, untrack } from "svelte";
import { getErrorMessage } from "#/lib/api/client.ts";
import { sessionRequest } from "#/lib/state/session.ts";

type FetchPage<T, Cursor> = (
  cursor: Cursor | undefined,
  signal: AbortSignal,
) => Promise<{
  items: T[];
  nextCursor?: Cursor | null;
}>;

export class PagedResults<T, Cursor> {
  items = $state<T[]>([]);
  cursor = $state<Cursor>();
  loading = $state(false);
  error = $state("");
  #fetch?: FetchPage<T, Cursor>;
  #signal?: AbortSignal;

  constructor(private readonly message: string) {}

  start(fetch: FetchPage<T, Cursor>) {
    this.#fetch = fetch;
    this.#signal = AbortSignal.any([getAbortSignal(), sessionRequest().signal]);
    this.items = [];
    this.cursor = undefined;
    this.loading = false;
    this.error = "";
    untrack(() => void this.load());
  }

  async load() {
    const signal = this.#signal;
    if (!signal || signal.aborted || !this.#fetch || this.loading) return;
    this.loading = true;
    this.error = "";
    try {
      const page = await this.#fetch(this.cursor, signal);
      if (signal.aborted) return;
      this.items = [...this.items, ...page.items];
      this.cursor = page.nextCursor ?? undefined;
    } catch (cause) {
      if (!signal.aborted) this.error = getErrorMessage(cause, this.message);
    } finally {
      if (!signal.aborted) this.loading = false;
    }
  }
}
