<script lang="ts">
import CodeXml from "@lucide/svelte/icons/code-xml";
import { CopyButton, Disclosure } from "@trakkin/svelte";
import type { Activity, ActivityEvidence } from "#/lib/api/generated/client.ts";

type Props = { event: Activity; evidence?: ActivityEvidence | null };

let { event, evidence }: Props = $props();

let open = $state(false);
const fields = $derived([
  ["Activity ID", event.id],
  ["Library ID", event.libraryId],
  ["Native item key", event.itemKey],
  ["Run ID", event.runId],
  ["Write ID", event.writeId],
  ["Provider event ID", evidence?.kind === "event" ? evidence.data.id : null],
  ["Scan ID", evidence?.kind === "scan" ? evidence.data.scanId : null],
]);
</script>

<Disclosure
  icon={CodeXml}
  label="Technical details"
  bind:open
  class="space-y-3 border-t border-border-subtle pt-4"
>
  {#if open}
    <dl class="grid grid-cols-[auto_minmax(0,1fr)] items-center gap-x-3 gap-y-1.5 text-meta">
      {#each fields as [name, value]}
        {#if value}
          <dt class="text-text-muted">{name}</dt>
          <dd class="flex min-w-0 items-center justify-between gap-2">
            <code class="wrap-anywhere text-text-secondary">{value}</code>
            <CopyButton
              iconOnly
              {value}
              label={`Copy ${name}`}
            />
          </dd>
        {/if}
      {/each}
    </dl>
    {#if evidence}
      <pre
        class="code-block max-h-72 text-meta"
        aria-label="Recorded event data">{JSON.stringify(evidence.data, null, 2)}</pre>
    {/if}
  {/if}
</Disclosure>
