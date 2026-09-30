<script lang="ts">
import { catalogHref } from "$/lib/api/catalog";
import type { ReviewDecision, WriteDetail, WriteStatus } from "$/lib/api/generated/client";
import type { SourceDirectoryEntry } from "$/lib/api/source-directory";
import ValueChanges from "$/lib/components/ValueChanges.svelte";
import { sentenceLabel } from "$/lib/presentation/format";
import { writeChanges } from "$/lib/presentation/synchronization";
import { ArrowRight, ArrowUpRight, Check, Library } from "@lucide/svelte";
import { Button, Chip, type ChipTone } from "@trakkin/svelte";

type Props = {
  write: WriteDetail;
  libraries: Map<string, SourceDirectoryEntry>;
  busy: boolean;
  onreview: (decision: ReviewDecision) => void;
};

let { write, libraries, busy, onreview }: Props = $props();

const tones: Partial<Record<WriteStatus, ChipTone>> = {
  review: "warning",
  queued: "info",
  dispatching: "info",
  applied: "success",
  failed: "danger",
  blocked: "warning",
};
const document = $derived(write.document);
const destination = $derived(libraries.get(document.destination));
const sources = $derived([
  ...new Set(document.contributors.map(({ source }) => libraries.get(source)?.source.displayName).filter(Boolean)),
]);
const changes = $derived(writeChanges(document));
</script>

<li class="min-w-0 space-y-2.5 border-b border-border-subtle px-(--dialog-padding) py-3.5 last:border-b-0">
  <div class="flex items-start justify-between gap-3">
    <div class="min-w-0 space-y-1">
      <h3 class="text-heading font-semibold wrap-anywhere">{document.title || document.itemKey}</h3>
      <div class="control-group flex-wrap text-meta wrap-anywhere text-text-muted">
        <Library
          size={13}
          aria-hidden="true"
        />
        {#if sources.length}
          <span>{sources.join(", ")}</span>
          <ArrowRight
            size={12}
            aria-hidden="true"
          /><span class="sr-only">to</span>
        {/if}
        {#if destination && document.operation !== "create"}
          <a
            class="inline-flex min-w-0 items-center gap-1 font-medium text-text-secondary hover:text-accent"
            title={`Open in ${destination.connection.displayName}`}
            href={catalogHref(destination.connection.id, document.destination)}
          >
            {destination.source.displayName}<ArrowUpRight
              size={12}
              aria-hidden="true"
            />
          </a>
        {:else}<span>{destination?.source.displayName ?? "Unavailable library"}</span>{/if}
        {#if document.operation === "create"}<Chip
            size="inline"
            tone="info">New library entry</Chip
          >{/if}
      </div>
    </div>
    <Chip
      size="inline"
      tone={tones[write.status]}
      status>{sentenceLabel(write.status)}</Chip
    >
  </div>
  <ValueChanges {changes} />
  {#if write.outcome === "unchanged"}<p class="text-meta text-text-muted">Already matched.</p>{/if}
  {#if document.operation === "create"}
    <p class="rounded-control border border-warning/15 bg-warning/5 px-2.5 py-2 text-meta text-warning">
      The provider may set defaults for the new entry.
    </p>
  {/if}
  {#if write.error}<p class="wrap-anywhere text-meta text-warning">{write.error}</p>{/if}
  {#if write.status === "review"}
    <div class="control-group flex-wrap justify-end">
      <Button
        size="sm"
        variant="ghost"
        disabled={busy}
        onclick={() => onreview({ action: "skip" })}>Skip</Button
      >
      <Button
        size="sm"
        icon={Check}
        disabled={busy}
        onclick={() => onreview({ action: "approve" })}>Approve</Button
      >
    </div>
  {/if}
</li>
