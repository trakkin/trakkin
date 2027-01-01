<script lang="ts">
import ArrowUpRight from "@lucide/svelte/icons/arrow-up-right";
import Ban from "@lucide/svelte/icons/ban";
import FileCode from "@lucide/svelte/icons/file-code";
import GitBranch from "@lucide/svelte/icons/git-branch";
import Library from "@lucide/svelte/icons/library";
import Pencil from "@lucide/svelte/icons/pencil";
import RotateCcw from "@lucide/svelte/icons/rotate-ccw";
import Trash from "@lucide/svelte/icons/trash";
import Undo2 from "@lucide/svelte/icons/undo-2";
import { MappingOperator, relationLabel } from "@trakkin/mapping-editor";
import { Button, CopyButton, Inspector, MediaArtwork, Panel, SectionHeading } from "@trakkin/svelte";
import { joined } from "@trakkin/svelte/format";
import { getAbortSignal, type Snippet } from "svelte";
import { getCatalogItem } from "#/lib/api/catalog.ts";
import type { MappingResult } from "#/lib/api/generated/client.ts";
import CatalogMetadata from "#/lib/components/catalog/CatalogMetadata.svelte";
import { catalogHref } from "#/lib/presentation/links.ts";
import { mappingSides, type MappingSide } from "#/lib/presentation/mappings.ts";
import { currentUser } from "#/lib/state/session.ts";
import MappingStatus from "#/routes/mappings/MappingStatus.svelte";

type Props = {
  claim: MappingResult;
  sourceName: (id: string) => string;
  busy: boolean;
  onclose: () => void;
  onedit: () => void;
  ondecision: () => void;
  onremove: (action: "delete" | "revert") => void;
  navigation: Snippet;
};

let { claim, sourceName, busy, onclose, onedit, ondecision, onremove, navigation }: Props = $props();

const upstream = $derived(claim.sources.some((source) => source !== "local"));
</script>

{#snippet entry({ reference, title, images, coverage, item }: MappingSide)}
  <div class="flex gap-3 p-3">
    <MediaArtwork
      frame="thumbnail"
      class="w-12 shrink-0 self-start"
      {images}
    >
      {#snippet placeholder()}
        <Library
          size={14}
          aria-hidden="true"
        />
      {/snippet}
    </MediaArtwork>
    <div class="min-w-0 flex-1 space-y-0.5 text-meta wrap-anywhere text-text-muted">
      {#if title !== reference}<p class="text-label font-medium text-text-primary">{title}</p>{/if}
      <p class={["font-mono", title === reference && "text-text-primary"]}>{reference}</p>
      <p class="text-accent">{coverage}</p>
      {#if item}
        <a
          class="inline-flex max-w-full items-center gap-1 hover:text-accent"
          href={catalogHref(item.connectionId, item.sourceId, item.itemKey)}
        >
          <span class="truncate">
            {joined(!item.direct && item.title, item.sourceName, item.connectionName)}
          </span>
          <ArrowUpRight
            size={12}
            aria-hidden="true"
            class="shrink-0"
          />
        </a>
        <div class="pt-1.5 empty:hidden">
          {#await getCatalogItem(item.sourceId, item.itemKey, getAbortSignal()) then { metadata }}
            <CatalogMetadata {metadata} />
          {:catch}
            <p>Couldn't load item metadata.</p>
          {/await}
        </div>
      {:else}
        <p>Not in your catalog</p>
      {/if}
    </div>
  </div>
{/snippet}

{#snippet actions()}
  {#if claim.rejected || upstream}
    <Button
      variant="ghost"
      disabled={busy}
      icon={claim.rejected ? Undo2 : Ban}
      onclick={ondecision}
    >
      {claim.rejected ? "Restore" : "Exclude"}
    </Button>
  {/if}
  {#if !upstream || claim.sources.includes("local")}
    <Button
      variant="ghost"
      disabled={busy}
      icon={upstream ? RotateCcw : Trash}
      onclick={() => onremove(upstream ? "revert" : "delete")}
    >
      {upstream ? "Revert to upstream" : "Delete"}
    </Button>
  {/if}
  <Button
    variant="primary"
    disabled={busy}
    icon={Pencil}
    onclick={onedit}
  >
    {upstream ? "Replace mapping" : "Edit mapping"}
  </Button>
{/snippet}

<Inspector
  title="Mapping"
  actions={navigation}
  {onclose}
  footer={$currentUser?.admin ? actions : undefined}
>
  {#key claim.claimId}
    <Panel class="overflow-hidden">
      <div class="flex items-center gap-2 border-b border-border-subtle bg-white/2 px-3 py-2">
        <MappingOperator
          value={claim.form.operator}
          inline
        />
        <strong class="grow text-label font-semibold">{relationLabel(claim.form.operator)}</strong>
        <MappingStatus rejected={claim.rejected} />
      </div>
      <div class="divide-y divide-border-subtle">
        {#each mappingSides(claim) as side}
          <div>
            {#each side as part (part.reference)}{@render entry(part)}{/each}
          </div>
        {/each}
      </div>
    </Panel>
    <section class="space-y-1">
      <SectionHeading
        level={3}
        icon={GitBranch}
      >
        Sources
      </SectionHeading>
      <ul class="divide-y divide-border-subtle text-label">
        {#each claim.sources as id (id)}
          <li class="flex items-center justify-between gap-3 py-2">
            <span class="min-w-0 truncate">{sourceName(id)}</span>
            {#if id === claim.selectedSource}<span class="shrink-0 text-meta text-success">In use</span>{/if}
          </li>
        {/each}
      </ul>
    </section>
    <section class="space-y-2">
      <div class="control-group">
        <SectionHeading
          class="grow"
          level={3}
          icon={FileCode}
        >
          Mapping record
        </SectionHeading>
        <CopyButton
          value={claim.canonicalRecord}
          label="Copy record"
        />
      </div>
      <pre class="code-block text-meta">{claim.canonicalRecord.trim()}</pre>
    </section>
  {/key}
</Inspector>
