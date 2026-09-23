<script lang="ts">
import type { PolicyResponse } from "$/lib/api/generated/client";
import type { SourceDirectory } from "$/lib/api/source-directory";
import { countLabel, formatInstant } from "$/lib/presentation/format";
import { resolve } from "$app/paths";
import { ArrowRight, Clock3, GitMerge, Pencil, Play, Plus, Trash } from "@lucide/svelte";
import { Button, Chip, EmptyState, IconButton, LoadingState, Panel, SectionHeading } from "@trakkin/svelte";

type Props = {
  policies: PolicyResponse[];
  directory: SourceDirectory;
  loading: boolean;
  starting?: string;
  oncreate: () => void;
  onstart: (policy: PolicyResponse) => Promise<void>;
  onedit: (policy: PolicyResponse) => void;
  onremove: (policy: PolicyResponse, trigger: HTMLElement) => void;
};

let { policies, directory, loading, starting, oncreate, onstart, onedit, onremove }: Props = $props();
</script>

<section
  aria-label="Synchronization policies"
  class="@container space-y-2.5"
>
  <div class="flex flex-wrap items-center justify-between gap-3 pb-1">
    <SectionHeading
      icon={GitMerge}
      class="flex-1">Policies</SectionHeading
    >
    <Button
      id="create-policy"
      disabled={!!starting}
      size="sm"
      icon={Plus}
      onclick={oncreate}>Create policy</Button
    >
  </div>
  {#each policies as policy (policy.id)}
    <Panel class="grid min-w-0 items-center gap-3 p-3 @2xl:grid-cols-[minmax(0,1fr)_auto]">
      <div class="min-w-0 space-y-1.5">
        <div class="control-group flex-wrap text-label">
          <h3 class="min-w-0 wrap-anywhere font-semibold">{policy.displayName}</h3>
          <Chip
            size="inline"
            tone={policy.intervalMinutes ? "success" : "neutral"}
            status
            >{policy.intervalMinutes ? `Every ${countLabel(policy.intervalMinutes, "minute")}` : "On demand"}</Chip
          >
          {#if policy.requiresReview}<Chip
              size="inline"
              tone="accent">Review required</Chip
            >{/if}
        </div>
        <p class="flex min-w-0 flex-wrap items-center gap-1.5 text-meta text-text-secondary">
          <span class="wrap-anywhere">{policy.source.name}</span>
          <ArrowRight
            size={13}
            class="shrink-0 text-text-disabled"
            aria-label="to"
          />
          <span class="wrap-anywhere">{policy.destination.name}</span>
        </p>
        {#if policy.nextRunAt}
          <p class="flex items-center gap-1 text-meta text-text-muted">
            <Clock3 size={12} />Next run {formatInstant(Date.parse(policy.nextRunAt))}
          </p>
        {/if}
      </div>
      <div class="control-group flex-wrap @2xl:justify-end">
        <Button
          size="sm"
          icon={Play}
          variant="primary"
          disabled={!!starting}
          loading={starting === policy.id}
          onclick={() => void onstart(policy)}>Run sync</Button
        >
        <div class="control-group shrink-0">
          <IconButton
            size="sm"
            icon={Pencil}
            label="Edit policy"
            disabled={!!starting}
            onclick={() => onedit(policy)}
          />
          <IconButton
            size="sm"
            icon={Trash}
            label="Delete policy"
            disabled={!!starting}
            onclick={(event: MouseEvent & { currentTarget: HTMLButtonElement }) =>
              onremove(policy, event.currentTarget)}
          />
        </div>
      </div>
    </Panel>
  {:else}
    {#if loading}<LoadingState
        inline
        label="Loading policies&hellip;"
      />
    {:else}<EmptyState
        icon={GitMerge}
        title="No policies yet"
        description={directory.sources.length < 2
          ? "Connect at least two libraries before creating a policy."
          : "A policy copies what you have watched from one library to another."}
      >
        {#snippet actions()}{#if directory.sources.length < 2}<Button
              href={resolve("/integrations/connections")}
              size="sm">Manage connections<ArrowRight size={14} /></Button
            >{/if}{/snippet}
      </EmptyState>{/if}
  {/each}
</section>
