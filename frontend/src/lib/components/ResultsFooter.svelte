<script
  lang="ts"
  generics="T, Cursor"
>
import { Button, LoadingState, Notice } from "@trakkin/svelte";
import type { PagedResults } from "#/lib/api/paged-results.svelte.ts";

type Props = {
  results: PagedResults<T, Cursor>;
  loadingLabel: string;
  moreLabel: string;
};

let { results, loadingLabel, moreLabel }: Props = $props();
</script>

{#if results.error}
  <Notice>
    {results.error}
    {#snippet actions()}<Button
        size="sm"
        onclick={() => results.load()}
      >
        Retry
      </Button>{/snippet}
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
