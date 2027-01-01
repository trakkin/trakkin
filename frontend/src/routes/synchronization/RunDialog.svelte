<script lang="ts">
import CalendarClock from "@lucide/svelte/icons/calendar-clock";
import { Chip, Dialog, LoadingState } from "@trakkin/svelte";
import { formatTimestamp, sentenceLabel } from "@trakkin/svelte/format";
import type { Policy, RunDetail } from "#/lib/api/generated/client.ts";
import type { LibraryDirectory } from "#/lib/api/library-directory.ts";
import { runTone, triggerLabel } from "#/lib/presentation/synchronization.ts";
import RunDetails from "#/routes/synchronization/RunDetails.svelte";

type Props = {
  detail?: RunDetail;
  loading: boolean;
  directory: LibraryDirectory;
  policies: Policy[];
  onclose: () => void;
  onedit: (policy: Policy) => void;
  onupdated: (detail: RunDetail) => void;
};

let { detail, loading, directory, policies, onclose, onedit, onupdated }: Props = $props();

const run = $derived(detail?.run);
</script>

<Dialog.Root
  open={!!detail || loading}
  onOpenChange={(open) => {
    if (!open) onclose();
  }}
>
  <Dialog.Content
    size={run && run.writeCount <= 1 && !run.findingCount ? "xl" : "wide"}
    expandable
    class="not-data-dialog-sheet:max-h-[90dvh]"
  >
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
            status
          >
            {sentenceLabel(run.status)}
          </Chip>
          <span class="inline-flex flex-wrap items-center gap-1.5">
            <CalendarClock
              size={13}
              aria-hidden="true"
            />{triggerLabel(run.trigger)} &middot;
            <time datetime={new Date(run.createdAt).toISOString()}>{formatTimestamp(run.createdAt)}</time>
          </span>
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
          {onupdated}
        />
      {/key}
    {:else if loading}
      <LoadingState label="Loading run&hellip;" />
    {/if}
  </Dialog.Content>
</Dialog.Root>
