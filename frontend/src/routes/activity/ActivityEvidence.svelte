<script lang="ts">
import GitCompare from "@lucide/svelte/icons/git-compare";
import Link2 from "@lucide/svelte/icons/link-2";
import RefreshCw from "@lucide/svelte/icons/refresh-cw";
import ScanLine from "@lucide/svelte/icons/scan-line";
import { Chip, SectionHeading } from "@trakkin/svelte";
import { sentenceLabel } from "@trakkin/svelte/format";
import type { Activity, ActivityEvidence } from "#/lib/api/generated/client.ts";
import MappingReferences from "#/lib/components/mappings/MappingReferences.svelte";
import ValueChanges from "#/lib/components/ValueChanges.svelte";
import { formatInstant } from "#/lib/presentation/format.ts";
import { changeLabels, findingLabels, writeChanges } from "#/lib/presentation/synchronization.ts";

type Props = { event: Activity; evidence: ActivityEvidence };

let { event, evidence }: Props = $props();

const tracking = (value?: boolean | null) => (value == null ? "Not observed" : value ? "Tracked" : "Not tracked");
const changes = $derived.by(() => {
  if (evidence.kind === "write") return writeChanges(evidence.data);
  if (evidence.kind !== "change") return [];
  const { fields, previousTracking, tracking: current } = evidence.data;
  const result = fields.map(changeLabels);
  if (previousTracking !== current)
    result.unshift({
      key: "tracking",
      label: "List entry",
      cleared: false,
      before: tracking(previousTracking),
      after: tracking(current),
    });
  return result;
});
</script>

{#if evidence.kind === "change" || evidence.kind === "write"}
  {const observed = $derived(evidence.kind === "change")}
  <section
    aria-label={observed ? "Observed changes" : "Synchronization changes"}
    class="space-y-2.5"
  >
    <SectionHeading
      level={3}
      icon={GitCompare}
    >
      {observed ? "What changed" : event.status === "review" ? "Proposed changes" : "Requested changes"}
    </SectionHeading>
    <ValueChanges {changes} />
    {#if evidence.kind === "write"}
      {#each evidence.data.events ?? [] as appended}
        <p class="text-label text-text-secondary">
          Append {appended.kind} event &middot; {appended.time.kind === "instant"
            ? formatInstant(appended.time.value)
            : appended.time.value}
        </p>
      {/each}
      {#if evidence.data.operation === "remove"}<p class="text-meta text-warning">
          Remove library entry
        </p>{:else if evidence.data.operation === "create"}<p class="text-meta text-text-muted">
          New library entry
        </p>{/if}
    {/if}
  </section>
{:else if evidence.kind === "scan"}
  <section
    aria-label="Scan result"
    class="space-y-2"
  >
    <SectionHeading
      level={3}
      icon={ScanLine}
    >
      Scan result
    </SectionHeading>
    <p class="text-label text-text-secondary">
      {evidence.data.itemCount.toLocaleString()}
      {evidence.data.itemCount === 1 ? "item" : "items"} scanned
    </p>
    {#if event.status === "partial"}<p class="text-meta text-text-muted">
        Items missing from this scan were kept.
      </p>{/if}
  </section>
{:else if evidence.kind === "run"}
  <section
    aria-label="Current run"
    class="space-y-2"
  >
    <SectionHeading
      level={3}
      icon={RefreshCw}
    >
      Current run
    </SectionHeading>
    {#if evidence.data.status !== event.status}
      <p class="text-label text-text-secondary">{sentenceLabel(evidence.data.status)}</p>
    {/if}
    <div class="flex flex-wrap gap-2">
      {#each Object.entries(evidence.data.writes) as [status, count] (status)}
        <Chip>{count.toLocaleString()} {status === "review" ? "to review" : sentenceLabel(status).toLowerCase()}</Chip>
      {:else}<p class="text-meta text-text-muted">No changes.</p>{/each}
    </div>
    {#if evidence.data.findings.length}
      <h4 class="pt-2 text-meta font-semibold text-text-muted">Findings</h4>
      <ul class="list-disc space-y-1 pl-4 text-label text-text-secondary">
        {#each evidence.data.findings as finding (`${finding.kind}:${finding.sourceId ?? ""}`)}
          <li>
            {findingLabels[finding.kind]}
            <span class="text-text-muted">&middot; {finding.count.toLocaleString()}</span>
          </li>
        {/each}
      </ul>
    {/if}
  </section>
{/if}

{#if (evidence.kind === "event" || evidence.kind === "write") && evidence.data.references.length}
  <section aria-label="Related identifiers">
    <SectionHeading
      level={3}
      icon={Link2}
    >
      Identifiers
    </SectionHeading>
    <MappingReferences references={evidence.data.references} />
  </section>
{/if}
