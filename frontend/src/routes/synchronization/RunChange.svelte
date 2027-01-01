<script lang="ts">
import ArrowRight from "@lucide/svelte/icons/arrow-right";
import ArrowUpRight from "@lucide/svelte/icons/arrow-up-right";
import Check from "@lucide/svelte/icons/check";
import ChevronRight from "@lucide/svelte/icons/chevron-right";
import TriangleAlert from "@lucide/svelte/icons/triangle-alert";
import { Button, Chip, type ChipTone, Notice } from "@trakkin/svelte";
import { formatTimestamp, sentenceLabel } from "@trakkin/svelte/format";
import { untrack } from "svelte";
import type { AttemptAction, ReviewDecision, WriteDetail, WriteStatus } from "#/lib/api/generated/client.ts";
import type { LibraryDirectoryEntry } from "#/lib/api/library-directory.ts";
import ValueChanges from "#/lib/components/ValueChanges.svelte";
import { libraryName } from "#/lib/presentation/connections.ts";
import { catalogHref } from "#/lib/presentation/links.ts";
import { fieldLabel, positionLabel, valueLabel, writeChanges } from "#/lib/presentation/synchronization.ts";
import RunArtwork from "#/routes/synchronization/RunArtwork.svelte";
import WriteEvidence from "#/routes/synchronization/WriteEvidence.svelte";

type Props = {
  write: WriteDetail;
  libraries: Map<string, LibraryDirectoryEntry>;
  busy: boolean;
  showRoute: boolean;
  nested: boolean;
  single: boolean;
  onresolve: (action: AttemptAction) => void;
  onreview: (decision: ReviewDecision) => void;
};

let { write, libraries, busy, showRoute, nested, single, onresolve, onreview }: Props = $props();

const tones: Partial<Record<WriteStatus, ChipTone>> = {
  queued: "info",
  dispatching: "info",
  reading_back: "info",
  applied: "success",
  failed: "danger",
  uncertain: "warning",
  blocked: "warning",
};
const detailsId = $props.id();
let expanded = $state(untrack(() => write.document.operation === "remove" && write.status === "review"));
let confirming = $state(false);
const document = $derived(write.document);
const destination = $derived(libraries.get(document.destination));
const sources = $derived([
  ...new Set(document.contributors.map(({ source }) => libraries.get(source)?.library.displayName).filter(Boolean)),
]);
const title = $derived(document.title || document.itemKey);
const removing = $derived(document.operation === "remove");
const changes = $derived(writeChanges(document));
const memberships = $derived(document.fields.filter(({ field }) => field.kind === "membership"));
const membership = $derived(memberships.length === 1 ? memberships[0] : undefined);
const listChange = $derived(
  membership?.field.kind === "membership" && membership.value?.kind === "flag"
    ? { name: membership.field.list, add: membership.value.value }
    : undefined,
);
const visibleChanges = $derived(
  listChange ? changes.filter((change) => change.key !== "membership:" + listChange.name) : changes,
);
const warnings = $derived.by(() => {
  const items: string[] = [];
  if (write.status !== "review") return items;
  if (removing)
    items.push(
      "Removing this entry may permanently erase notes, list memberships and provider history. Media files stay in place.",
    );
  if (document.origin === "recovery" && document.locks?.length)
    items.push(
      document.locks.some((l) => l.mode === "permanent")
        ? "Includes permanent locks. Review protection before approving."
        : "Restored values stay locked until their sources change.",
    );
  if (!listChange && memberships.some(({ value }) => value?.kind === "flag" && !value.value))
    items.push("This removes the item from a list.");
  if (changes.some((change) => change.cleared)) items.push("This change clears a value.");
  if (
    document.origin === "policy" &&
    document.fields.some(({ value }) => value?.kind === "status" && value.value === "repeating")
  )
    items.push("This starts a new pass. Progress may reset, but past completions are preserved.");
  return items;
});
</script>

<li class={["min-w-0", removing ? "bg-warning/5" : expanded && "bg-surface-raised/50"]}>
  <div class="interactive-row relative flex min-w-0 items-center gap-3 px-(--dialog-padding) py-3.5">
    <RunArtwork
      artwork={write.artwork}
      {title}
      {nested}
    />
    <div class="min-w-0 flex-1 space-y-1">
      <div class="flex flex-wrap items-center gap-x-3 gap-y-1">
        <h3 class="mr-auto min-w-0 text-body font-semibold wrap-anywhere">
          <button
            type="button"
            class="cursor-pointer text-left outline-none after:absolute after:inset-0 focus-visible:after:ring-2 focus-visible:after:ring-inset focus-visible:after:ring-accent"
            aria-expanded={expanded}
            aria-controls={expanded ? detailsId : undefined}
            onclick={() => {
              expanded = !expanded;
              confirming = false;
            }}
          >
            {title}
          </button>
        </h3>
        {#if removing}
          <span class="text-label font-medium text-warning">Remove library entry</span>
        {:else if listChange}
          <span
            class={["text-label font-medium wrap-anywhere", listChange.add ? "text-text-secondary" : "text-warning"]}
          >
            {listChange.add ? "Add to" : "Remove from"}
            {listChange.name}
          </span>
        {:else if document.operation === "create"}
          <span class="text-meta text-text-secondary">New library entry</span>
        {/if}
        {#if write.status !== "review"}
          <Chip
            size="inline"
            tone={tones[write.status]}
            status
          >
            {sentenceLabel(write.status)}
          </Chip>
        {/if}
      </div>
      {#if showRoute || (document.operation === "create" && listChange)}
        <div class="flex flex-wrap items-center gap-x-3 gap-y-1 text-meta wrap-anywhere text-text-muted">
          {#if showRoute}
            <span>
              {libraryName(destination)}
            </span>
          {/if}
          {#if document.operation === "create" && listChange}<span>New library entry</span>{/if}
        </div>
      {/if}
      {#if write.position.length}
        <p class="text-meta text-text-muted">
          {positionLabel(write.position)}{#if write.sourcePosition.length}
            {" "}(from {positionLabel(write.sourcePosition)})
          {/if}
        </p>
      {/if}
      {#if removing}
        {#each document.before as field}
          <p class="text-meta wrap-anywhere text-text-secondary">
            {fieldLabel(field.field)} &middot; {valueLabel(field.value)}
          </p>
        {/each}
      {:else}
        <ValueChanges
          changes={visibleChanges}
          highlight
        />
      {/if}
      {#if write.outcome === "unchanged"}
        <p class="text-meta text-text-muted">Already matched. No change to undo.</p>
      {/if}
      {#each document.events ?? [] as event}
        <p class="text-label text-text-secondary">
          Completed {event.time.kind === "instant" ? formatTimestamp(event.time.value) : event.time.value}
        </p>
      {/each}
      {#if write.undated}
        <p class="text-meta text-text-muted">
          The source doesn't say when.
          {#if document.effects.includes("dates")}The destination may enter today's date.{/if}
        </p>
      {/if}
      {#if document.derivedStatus}<p class="text-meta text-text-muted">Status follows the new progress.</p>{/if}
      {#if warnings.length}
        <div
          role="note"
          class="flex items-start gap-2 text-meta text-text-secondary"
        >
          <TriangleAlert
            size={14}
            class="mt-0.5 shrink-0 text-warning"
            aria-hidden="true"
          />
          <div class="space-y-1">
            {#each warnings as warning}<p>{warning}</p>{/each}
          </div>
        </div>
      {/if}
      {#if write.error}<Notice tone={write.status === "failed" ? "danger" : "warning"}>{write.error}</Notice>{/if}
      {#if write.resolution}<p class="text-meta text-text-secondary">{write.resolution}</p>{/if}
    </div>
    <ChevronRight
      size={15}
      class={["shrink-0 text-text-muted transition-transform", expanded && "rotate-90"]}
      aria-hidden="true"
    />
  </div>
  {#if write.status === "uncertain" && write.attempts > 0}
    <div class="mx-(--dialog-padding) space-y-2 border-t border-border-subtle pt-2.5 pb-3">
      <p class="text-meta text-text-secondary">
        The provider may have applied this change on attempt {write.attempts}. Checking again or acknowledging the
        result won't resend it.
      </p>
      <div class="flex flex-wrap gap-2">
        <Button
          size="sm"
          disabled={busy}
          onclick={() => onresolve("check_again")}
        >
          Check again
        </Button>
        {#if !write.resolution}
          <Button
            size="sm"
            variant="ghost"
            disabled={busy}
            onclick={() => onresolve("acknowledge")}
          >
            Acknowledge unknown outcome
          </Button>
        {/if}
      </div>
    </div>
  {/if}

  {#if expanded}
    <div
      id={detailsId}
      class="mx-(--dialog-padding) space-y-2 border-t border-border-subtle pt-2.5 pb-3"
    >
      {#if showRoute || nested || document.origin !== "policy"}
        <div class="flex flex-wrap items-center gap-1.5 text-meta wrap-anywhere text-text-muted">
          {#if document.origin !== "policy" || sources.length}
            <span>
              {document.origin === "edit"
                ? "Catalog edit"
                : document.origin === "recovery"
                  ? "Recovery"
                  : sources.join(", ")}
            </span>
            <ArrowRight
              size={12}
              aria-hidden="true"
            /><span class="sr-only">to</span>
          {/if}
          {#if destination && document.operation !== "create"}
            <a
              class="inline-flex items-center gap-1 font-medium text-text-secondary hover:text-accent"
              href={catalogHref(destination.connection.id, document.destination, document.itemKey)}
            >
              {libraryName(destination)}<ArrowUpRight
                size={12}
                aria-hidden="true"
              />
            </a>
          {:else}
            <span>{libraryName(destination)}</span>
          {/if}
        </div>
      {:else if destination && document.operation !== "create"}
        <a
          class="inline-flex items-center gap-1 text-meta text-text-secondary hover:text-accent"
          href={catalogHref(destination.connection.id, document.destination, document.itemKey)}
        >
          Open in catalog <ArrowUpRight
            size={12}
            aria-hidden="true"
          />
        </a>
      {/if}
      {#if document.operation === "create" && write.status === "review"}
        <p class="text-meta text-text-secondary">
          The provider may set defaults for the new entry, including its list status.
        </p>
      {/if}
      <div class="flex flex-wrap items-center justify-between gap-x-3 gap-y-2">
        <WriteEvidence
          {write}
          {libraries}
        />
        {#if write.status === "review"}
          <div class="control-group ml-auto flex-wrap justify-end">
            <Button
              size="sm"
              variant="ghost"
              disabled={busy}
              onclick={() => onreview({ action: "skip" })}
            >
              Skip
            </Button>
            {#if document.fields.length}
              <Button
                size="sm"
                variant="ghost"
                title="Skip and lock these fields until the sources change"
                disabled={busy}
                onclick={() => onreview({ action: "skip_and_lock", mode: "until_sources_change" })}
              >
                Skip and lock
              </Button>
            {/if}
            {#if removing}
              {#if confirming}
                <Button
                  size="sm"
                  variant="ghost"
                  onclick={() => (confirming = false)}
                >
                  Keep entry
                </Button>
                <Button
                  size="sm"
                  variant="danger"
                  disabled={busy}
                  onclick={() => {
                    confirming = false;
                    onreview({ action: "confirm_removal" });
                  }}
                >
                  Confirm removal
                </Button>
              {:else}
                <Button
                  size="sm"
                  disabled={busy}
                  variant="danger"
                  onclick={() => (confirming = true)}
                >
                  Review removal
                </Button>
              {/if}
            {:else if !single}
              <Button
                size="sm"
                icon={Check}
                disabled={busy}
                onclick={() => onreview({ action: "approve" })}
              >
                Approve
              </Button>
            {/if}
          </div>
        {/if}
      </div>
    </div>
  {/if}
</li>
