<script lang="ts">
import type { ConnectionSource } from "$/lib/api/connections";
import ConnectionSourceRow from "$/routes/integrations/connections/ConnectionSourceRow.svelte";
import { Library, RefreshCw } from "@lucide/svelte";
import { Button, EmptyState, LoadingState } from "@trakkin/svelte";

type Props = {
  sources: ConnectionSource[];
  discovering: boolean;
  ondiscover: () => void;
};

let { sources, discovering, ondiscover }: Props = $props();
</script>

<section
  class="border-t border-border-subtle"
  aria-label="Connection sources"
>
  <header class="page-gutter flex flex-wrap items-center justify-between gap-2 py-3">
    <div>
      <h3 class="text-label font-medium text-text-primary">Sources</h3>
      <p class="mt-0.5 text-meta text-text-muted">{sources.length} discovered</p>
    </div>
    {#if discovering}
      <LoadingState
        inline
        label="Discovering sources"
      />
    {:else}
      <Button
        onclick={ondiscover}
        size="sm"
        variant="ghost"
        icon={RefreshCw}>Discover</Button
      >
    {/if}
  </header>
  {#if sources.length === 0}
    {#if !discovering}
      <EmptyState
        compact
        icon={Library}
        class="border-t border-border-subtle"
        title="No sources discovered"
        description="Choose Discover to check this account for libraries."
      />
    {/if}
  {:else}
    <div class="divide-y divide-border-subtle border-t border-border-subtle">
      {#each sources as source (source.id)}
        <ConnectionSourceRow
          {source}
          disabled={discovering}
        />
      {/each}
    </div>
  {/if}
</section>
