<script lang="ts">
import type { Policy, RunDetail } from "$/lib/api/generated/client";
import type { SourceDirectory } from "$/lib/api/source-directory";
import { formatInstant, sentenceLabel } from "$/lib/presentation/format";
import { runTone, triggerLabel } from "$/lib/presentation/synchronization";
import RunDetails from "$/routes/synchronization/RunDetails.svelte";
import { CalendarClock } from "@lucide/svelte";
import { Chip, Dialog, LoadingState } from "@trakkin/svelte";

type Props = {
  detail?: RunDetail;
  loading: boolean;
  directory: SourceDirectory;
  policies: Policy[];
  onclose: () => void;
  onedit: (policy: Policy) => void;
  onupdate: (detail: RunDetail) => void;
};

let { detail, loading, directory, policies, onclose, onedit, onupdate }: Props = $props();

const run = $derived(detail?.run);
</script>

<Dialog.Root
  open={!!detail || loading}
  onOpenChange={(open) => {
    if (!open) onclose();
  }}
>
  <Dialog.Drawer>
    <Dialog.Header
      title={run?.name ?? "Synchronization run"}
      closeLabel="Close run"
      {onclose}
    >
      {#snippet description()}
        {#if run}
          <Chip
            size="inline"
            tone={runTone(run.status)}
            status>{sentenceLabel(run.status)}</Chip
          >
          <span class="inline-flex flex-wrap items-center gap-1.5"
            ><CalendarClock
              size={13}
              aria-hidden="true"
            />{triggerLabel(run.trigger)} &middot;
            <time datetime={new Date(run.createdAt).toISOString()}>{formatInstant(run.createdAt)}</time></span
          >
        {/if}
      {/snippet}
    </Dialog.Header>
    {#if detail}
      {#key detail.run.id}
        <RunDetails
          {detail}
          {directory}
          {policies}
          {onedit}
          {onupdate}
        />
      {/key}
    {:else if loading}
      <LoadingState label="Loading run&hellip;" />
    {/if}
  </Dialog.Drawer>
</Dialog.Root>
