<script lang="ts">
import { Button, LoadingState, Notice } from "@trakkin/svelte";
import type { PagedResults } from "#/lib/state/paged-results.svelte.ts";

type Props = {
  results: Pick<PagedResults<unknown, unknown>, "cursor" | "error" | "load" | "loading">;
  loadingLabel: string;
  moreLabel: string;
  /** Starts over instead of loading the next page again. */
  onretry?: () => void;
};

let { results, loadingLabel, moreLabel, onretry = () => results.load() }: Props = $props();
</script>

{#if results.error}
  <Notice>
    {results.error}
    {#snippet actions()}
      <Button
        size="sm"
        onclick={onretry}
      >
        Retry
      </Button>
    {/snippet}
  </Notice>
{:else if results.cursor != null}
  <Button
    size="sm"
    loading={results.loading}
    onclick={() => results.load()}
  >
    {moreLabel}
  </Button>
{:else if results.loading}
  <LoadingState
    inline
    label={loadingLabel}
  />
{/if}
