import { refreshWhileVisible } from "@trakkin/svelte/polling";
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
  #pages = 0;

  constructor(private readonly message: string) {}

  start(fetch: FetchPage<T, Cursor>, refresh?: () => number | undefined) {
    this.#fetch = fetch;
    this.#pages = 0;
    this.#signal = AbortSignal.any([getAbortSignal(), sessionRequest().signal]);
    this.items = [];
    this.cursor = undefined;
    this.loading = false;
    this.error = "";
    const signal = this.#signal;
    untrack(() => {
      void this.load();
      if (!refresh) return;
      const paused = () => this.loading || this.#pages > 1 || !refresh();
      refreshWhileVisible(
        signal,
        () => refresh() ?? 15_000,
        async (signal) => {
          if (paused()) return;
          const page = await fetch(undefined, signal);
          if (signal.aborted || paused()) return;
          this.items = page.items;
          this.cursor = page.nextCursor ?? undefined;
          this.error = "";
          this.#pages = 1;
        },
      );
    });
  }

  async load() {
    const signal = this.#signal;
    if (!signal || signal.aborted || !this.#fetch || this.loading) return;
    this.loading = true;
    this.error = "";
    try {
      const page = await this.#fetch(this.cursor, signal);
      if (signal.aborted) return;
      this.#pages++;
      this.items = [...this.items, ...page.items];
      this.cursor = page.nextCursor ?? undefined;
    } catch (cause) {
      if (!signal.aborted) this.error = getErrorMessage(cause, this.message);
    } finally {
      if (!signal.aborted) this.loading = false;
    }
  }
}
