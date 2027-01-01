<script lang="ts">
import { Disclosure } from "@trakkin/svelte";
import { sentenceLabel } from "@trakkin/svelte/format";
import type { WriteDetail } from "#/lib/api/generated/client.ts";
import type { SourceDirectoryEntry } from "#/lib/api/source-directory.ts";
import MappingReferences from "#/lib/components/mappings/MappingReferences.svelte";
import { formatInstant } from "#/lib/presentation/format.ts";
import { fieldLabel, valueLabel } from "#/lib/presentation/synchronization.ts";

type Props = { write: WriteDetail; libraries: Map<string, SourceDirectoryEntry> };

let { write, libraries }: Props = $props();

const document = $derived(write.document);
</script>

<Disclosure
  compact
  class="text-meta wrap-anywhere text-text-muted open:basis-full"
  label="How Trakkin chose these values"
>
  <div class="mt-2.5 space-y-2 rounded-control bg-white/3 p-3">
    {#each document.contributors as contributor}
      {const library = $derived(libraries.get(contributor.source))}
      <div class="space-y-1 border-b border-border-subtle pb-2">
        <p class="font-medium text-text-secondary">
          {library ? [library.connection.displayName, library.source.displayName].join(" / ") : contributor.source}
        </p>
        <p>
          <code>{contributor.itemKey}</code>{contributor.changedAt != null
            ? " \u00b7 " + formatInstant(contributor.changedAt)
            : ""}
          {#if contributor.matchedVia}&middot; matched via <code>{contributor.matchedVia}</code>{/if}
        </p>
        {#if contributor.observation}
          <p class="text-text-secondary">
            {fieldLabel(contributor.observation.field)}: {valueLabel(
              contributor.observation.value ?? null,
              contributor.progressCounter,
            )}
            {#if contributor.destinationField}&rarr; {fieldLabel(contributor.destinationField)}{/if}
            {#if contributor.rounded}(rounded to the destination scale){/if}
          </p>
        {/if}
      </div>
    {/each}
    <p>Destination key: {document.itemKey}</p>
    {#if document.references.length}<MappingReferences references={document.references} />{/if}
    {#if document.effects.length}<p>May affect: {document.effects.map(sentenceLabel).join(", ")}</p>{/if}
    <p>Operation: {write.id} &middot; Delivery attempts: {write.attempts}</p>
    {#if document.mutation}
      <p>
        {document.mutation.checksRevision ? "Checks destination revision" : "No revision check"} &middot; {document
          .mutation.atomic
          ? "Atomic"
          : "Partial changes possible"} &middot; {document.mutation.deduplicatesOperations
          ? "Deduplicates operation IDs"
          : "Checks the destination before retrying"}
      </p>
    {/if}
    {#each write.effectReceipts ?? [] as receipt}
      <p>
        {receipt.field ? fieldLabel(receipt.field) : sentenceLabel(receipt.channel)}: {receipt.confirmed
          ? "Confirmed"
          : "Not confirmed"}
      </p>
    {/each}
  </div>
</Disclosure>
