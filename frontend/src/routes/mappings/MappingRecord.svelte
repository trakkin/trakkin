<script lang="ts">
import type { MappingResult, MappingSourceResponse as MappingSource } from "$/lib/api/generated/client";
import MappingOperator from "$/lib/components/mappings/MappingOperator.svelte";
import { ChevronRight, Library } from "@lucide/svelte";
import { MetadataGrid } from "@trakkin/svelte";

type Props = {
  claim: MappingResult;
  sources: MappingSource[];
};

let { claim, sources }: Props = $props();

const label = (id: string) => sources.find((source) => source.id === id)?.displayName ?? id;
const origins = $derived(claim.sources.map(label).join(", "));
const selected = $derived(claim.selectedSource ? label(claim.selectedSource) : undefined);
</script>

<li class="page-gutter interactive-row min-w-0">
  <details class="group/record min-w-0">
    <summary
      aria-label={`Details for ${claim.canonicalStatement}`}
      class="mapping-claim-grid min-h-11 cursor-pointer list-none rounded-control py-2 outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-accent [&::-webkit-details-marker]:hidden"
    >
      <span class="col-span-full flex min-w-0 items-center gap-2 sm:col-auto">
        <ChevronRight
          aria-hidden="true"
          size={12}
          class="shrink-0 text-text-muted transition-transform group-open/record:rotate-90 group-open/record:text-accent"
        />
        <span
          title={claim.canonicalStatement}
          class="grid min-w-0 flex-1 grid-cols-[minmax(0,1fr)_auto] font-mono text-meta text-text-secondary sm:block sm:truncate sm:text-label"
        >
          <span class="truncate">{claim.left}</span>{" "}<MappingOperator value={claim.operator} />{" "}<span
            class="col-span-full truncate">{claim.right}</span
          >
        </span>
        {#if claim.inCatalog}
          <span
            title="In catalog"
            class="shrink-0 text-text-muted"
            ><Library
              size={12}
              aria-hidden="true"
            /><span class="sr-only">In catalog</span></span
          >
        {/if}
      </span>
      <span
        class="truncate text-meta text-text-muted sm:hidden xl:block"
        title={origins}>{selected ?? origins}</span
      >
    </summary>
    <div class="@container mb-3 min-w-0 space-y-3 rounded-panel border border-border-subtle bg-surface-panel p-3">
      <div class="grid min-w-0 gap-3 text-meta @lg:grid-cols-2">
        {#each [claim.left, claim.right] as side, index}
          <div class="min-w-0">
            <span class="text-text-muted">{index === 0 ? "Left" : "Right"}</span>
            <p class="mt-0.5 font-mono wrap-anywhere text-text-secondary">{side}</p>
          </div>
        {/each}
      </div>
      <MetadataGrid
        items={[
          ["Claim ID", claim.claimId, true],
          ["Selected source", selected ?? "None"],
          ["Sources", origins],
        ]}
      />
      {#if claim.metadata.length}
        <div class="text-meta">
          <p class="text-text-muted">Annotations ({claim.metadata.length})</p>
          <pre class="mt-1 text-text-secondary">{claim.metadata.join("\n")}</pre>
        </div>
      {/if}
    </div>
  </details>
</li>
