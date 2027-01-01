import { onDestroy, onMount } from "svelte";
import { SvelteSet } from "svelte/reactivity";
import { getErrorMessage } from "#/lib/api/client.ts";
import {
  listProviders,
  listProviderSources,
  type ProviderResponse as Provider,
  type ProviderSourceResponse as ProviderSource,
} from "#/lib/api/generated/client.ts";
import { latestRequest } from "#/lib/api/latest-request.ts";

/** The providers and their sources, and the changes that are running on them. */
export class ProviderDirectory {
  sources = $state.raw<ProviderSource[]>([]);
  providers = $state.raw<Provider[]>([]);
  loading = $state(true);
  loaded = $state(false);
  error = $state("");
  readonly #busy = new SvelteSet<string>();
  readonly #lifetime = new AbortController();
  readonly #request = latestRequest();

  constructor(private readonly onload?: () => void) {
    onMount(() => void this.load());
    onDestroy(() => this.#lifetime.abort());
  }

  get signal() {
    return this.#lifetime.signal;
  }

  busy(key: string) {
    return this.#busy.has(key);
  }

  load = async () => {
    const signal = this.#request.start(this.signal);
    this.loading = true;
    this.error = "";
    try {
      const [sources, providers] = await Promise.all([listProviderSources({ signal }), listProviders({ signal })]);
      if (signal.aborted) return;
      this.sources = sources;
      this.providers = providers;
      this.loaded = true;
      this.onload?.();
    } catch (cause) {
      if (!signal.aborted) this.error = getErrorMessage(cause, "Couldn't load providers.");
    } finally {
      if (!signal.aborted) this.loading = false;
    }
  };

  /** Runs one change per key at a time, then loads again. */
  async change(
    key: string,
    run: (signal: AbortSignal) => Promise<unknown>,
    onerror = (message: string) => {
      this.error = message;
    },
  ) {
    const { signal } = this;
    if (signal.aborted || this.#busy.has(key)) return false;
    this.#busy.add(key);
    this.error = "";
    try {
      await run(signal);
      if (signal.aborted) return false;
      await this.load();
      return !signal.aborted;
    } catch (cause) {
      if (signal.aborted) return false;
      await this.load();
      if (!signal.aborted) onerror(getErrorMessage(cause, "Couldn't update the provider."));
      return false;
    } finally {
      this.#busy.delete(key);
    }
  }
}
