<script lang="ts">
import Ban from "@lucide/svelte/icons/ban";
import ChevronRight from "@lucide/svelte/icons/chevron-right";
import Library from "@lucide/svelte/icons/library";
import Pencil from "@lucide/svelte/icons/pencil";
import RotateCcw from "@lucide/svelte/icons/rotate-ccw";
import Trash from "@lucide/svelte/icons/trash";
import Undo2 from "@lucide/svelte/icons/undo-2";
import { MappingOperator } from "@trakkin/mapping-editor";
import { Chip, IconButton, MetadataGrid } from "@trakkin/svelte";
import type { MappingResult, MappingSourceResponse as MappingSource } from "#/lib/api/generated/client.ts";
import CatalogMatches from "#/lib/components/mappings/CatalogMatches.svelte";
import { currentUser } from "#/lib/state/session.ts";

type Props = {
  claim: MappingResult;
  sources: MappingSource[];
  busy: boolean;
  onedit: () => void;
  ondecision: () => void;
  onremove: (action: "delete" | "revert") => void;
};

let { claim, sources, busy, onedit, ondecision, onremove }: Props = $props();

const upstream = $derived(claim.sources.some((source) => source !== "local"));
const label = (id: string) => sources.find((source) => source.id === id)?.displayName ?? id;
const origins = $derived(claim.sources.map(label).join(", "));
const selected = $derived(claim.selectedSource ? label(claim.selectedSource) : undefined);
let open = $state(false);
const statusId = $props.id();
const hasMatches = $derived(!!claim.catalogItems?.length);
</script>

<li
  class="page-gutter interactive-row relative min-w-0"
  data-rejected={claim.rejected}
>
  <details
    bind:open
    class="group/record min-w-0"
  >
    <summary
      aria-label={`Details for ${claim.canonicalStatement}`}
      aria-describedby={statusId}
      class="mapping-claim-grid min-h-11 cursor-pointer list-none rounded-control py-2 outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-accent [&::-webkit-details-marker]:hidden"
    >
      <span class="col-span-full flex min-w-0 items-center gap-2 sm:col-auto">
        <ChevronRight
          aria-hidden="true"
          size={12}
          class="shrink-0 text-text-muted transition-transform group-open/record:rotate-90 group-open/record:text-accent"
        />
        <span class="grid min-w-0 flex-1 sm:flex sm:items-center sm:gap-3">
          {#if hasMatches}
            <CatalogMatches
              items={claim.catalogItems}
              mode="summary"
            />
          {/if}
          <span
            title={claim.canonicalStatement}
            class={[
              "min-w-0 flex-1 font-mono text-meta",
              hasMatches
                ? "flex items-center gap-1 text-text-muted"
                : "grid grid-cols-[minmax(0,1fr)_auto] text-text-secondary sm:block sm:truncate sm:text-label",
              claim.rejected && "opacity-65",
            ]}
          >
            <span class="truncate">{claim.left}</span>{" "}<MappingOperator
              value={claim.operator}
              inline
            />{" "}<span class="col-span-full truncate">{claim.right}</span>
          </span>
        </span>
        {#if claim.inCatalog && !hasMatches}
          <span
            title="In catalog"
            class="shrink-0 text-text-muted"
          >
            <Library
              size={12}
              aria-hidden="true"
            /><span class="sr-only">In catalog</span>
          </span>
        {/if}
      </span>
      <span
        class="order-last truncate text-meta text-text-muted sm:order-0 sm:hidden xl:block"
        title={origins}
      >
        {selected ?? origins}
      </span>
      <Chip
        id={statusId}
        class="justify-self-start max-sm:ml-5"
        size="inline"
        tone={claim.rejected ? "neutral" : "success"}
        status
      >
        {claim.rejected ? "Excluded" : "Valid"}
      </Chip>
    </summary>
    <div class="@container mb-3 min-w-0 space-y-3 rounded-panel border border-border-subtle bg-surface-panel p-3">
      {#if open && hasMatches}<CatalogMatches
          items={claim.catalogItems}
          mode="details"
        />{/if}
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
  {#if $currentUser?.admin}<div class="control-group absolute top-3.5 right-(--page-gutter) sm:top-2.5">
      <IconButton
        disabled={busy}
        label={upstream ? "Replace mapping" : "Edit mapping"}
        onclick={onedit}
        size="xs"
        icon={Pencil}
      />
      {#if claim.rejected || upstream}<IconButton
          disabled={busy}
          label={claim.rejected ? "Restore mapping" : "Suppress mapping"}
          onclick={ondecision}
          size="xs"
          icon={claim.rejected ? Undo2 : Ban}
        />{/if}
      {#if !upstream}<IconButton
          disabled={busy}
          label="Delete mapping"
          onclick={() => onremove("delete")}
          size="xs"
          icon={Trash}
        />{/if}
      {#if upstream && claim.sources.includes("local")}<IconButton
          disabled={busy}
          label="Revert to upstream"
          onclick={() => onremove("revert")}
          size="xs"
          icon={RotateCcw}
        />{/if}
    </div>{/if}
</li>
