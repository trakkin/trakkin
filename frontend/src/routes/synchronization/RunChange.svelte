<script lang="ts">
import ArrowRight from "@lucide/svelte/icons/arrow-right";
import ArrowUpRight from "@lucide/svelte/icons/arrow-up-right";
import Check from "@lucide/svelte/icons/check";
import Library from "@lucide/svelte/icons/library";
import TriangleAlert from "@lucide/svelte/icons/triangle-alert";
import { Button, Chip, Notice, type ChipTone } from "@trakkin/svelte";
import { sentenceLabel } from "@trakkin/svelte/format";
import { catalogHref } from "#/lib/api/catalog.ts";
import type { AttemptAction, ReviewDecision, WriteDetail, WriteStatus } from "#/lib/api/generated/client.ts";
import type { SourceDirectoryEntry } from "#/lib/api/source-directory.ts";
import ValueChanges from "#/lib/components/ValueChanges.svelte";
import { formatInstant } from "#/lib/presentation/format.ts";
import { fieldLabel, valueLabel, writeChanges } from "#/lib/presentation/synchronization.ts";
import WriteEvidence from "#/routes/synchronization/WriteEvidence.svelte";

type Props = {
  write: WriteDetail;
  libraries: Map<string, SourceDirectoryEntry>;
  busy: boolean;
  onresolve: (action: AttemptAction) => void;
  onreview: (decision: ReviewDecision) => void;
};

let { write, libraries, busy, onreview, onresolve }: Props = $props();

const tones: Partial<Record<WriteStatus, ChipTone>> = {
  review: "warning",
  queued: "info",
  dispatching: "info",
  reading_back: "info",
  applied: "success",
  failed: "danger",
  uncertain: "warning",
  blocked: "warning",
};
const document = $derived(write.document);
const destination = $derived(libraries.get(document.destination));
const sources = $derived([
  ...new Set(document.contributors.map(({ source }) => libraries.get(source)?.source.displayName).filter(Boolean)),
]);
let confirming = $state(false);
const removing = $derived(document.operation === "remove");
const changes = $derived(writeChanges(document));
const history = $derived(!!document.events?.length);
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
  if (document.operation === "create")
    items.push("The provider may set defaults for the new entry, including its list status.");
  if (document.fields.some(({ field, value }) => field.kind === "membership" && value?.kind === "flag" && !value.value))
    items.push("This change removes the item from a list.");
  if (changes.some((change) => change.cleared)) items.push("This change clears a value.");
  if (history)
    items.push(
      "Adding a play may change progress or mark this item as watched. If the sync stops early, the play may keep today's date.",
    );
  else if (document.effects.includes("history"))
    items.push("The provider may add a play to your history even if history sync is off.");
  if (
    document.origin === "policy" &&
    document.fields.some(({ value }) => value?.kind === "status" && value.value === "repeating")
  )
    items.push("This starts a new pass. Progress may reset, but past completions are preserved.");
  return items;
});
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
            class="inline-flex min-w-0 items-center gap-1 font-medium text-text-secondary hover:text-accent"
            title={`Open in ${destination.connection.displayName}`}
            href={catalogHref(destination.connection.id, document.destination, document.itemKey)}
          >
            {destination.source.displayName}<ArrowUpRight
              size={12}
              aria-hidden="true"
            />
          </a>
        {:else}<span>{destination?.source.displayName ?? "Unavailable library"}</span>{/if}
        {#if document.operation === "create"}<Chip
            size="inline"
            tone="info"
          >
            New library entry
          </Chip>{/if}
      </div>
    </div>
    <Chip
      size="inline"
      tone={tones[write.status]}
      status
    >
      {sentenceLabel(write.status)}
    </Chip>
  </div>
  {#if removing}
    <p class="text-label font-medium text-warning">Remove library entry</p>
    {#each document.before as field}
      <p class="text-meta wrap-anywhere">{fieldLabel(field.field)} &middot; {valueLabel(field.value)}</p>
    {/each}
  {:else}
    <ValueChanges {changes} />
  {/if}
  {#if write.outcome === "unchanged"}<p class="text-meta text-text-muted">Already matched. No change to undo.</p>{/if}
  {#each document.events ?? [] as event}
    <p class="text-label text-text-secondary">
      Append completion from {event.time.kind === "instant" ? formatInstant(event.time.value) : event.time.value}
    </p>
  {/each}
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
  {#if write.status === "uncertain" && write.attempts > 0}
    <p class="text-meta text-text-secondary">
      The provider may have applied this change on attempt {write.attempts}. Checking again or acknowledging the result
      won't resend it.
    </p>
    <div class="flex flex-wrap gap-2">
      <Button
        size="sm"
        variant="secondary"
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
              variant="secondary"
              disabled={busy}
              onclick={() => (confirming = true)}
            >
              Review removal
            </Button>
          {/if}
        {:else}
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
</li>
