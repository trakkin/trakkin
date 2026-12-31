<script lang="ts">
import { goto } from "$app/navigation";
import ArrowRight from "@lucide/svelte/icons/arrow-right";
import Database from "@lucide/svelte/icons/database";
import Download from "@lucide/svelte/icons/download";
import Ellipsis from "@lucide/svelte/icons/ellipsis";
import GitBranch from "@lucide/svelte/icons/git-branch";
import GitFork from "@lucide/svelte/icons/git-fork";
import GripVertical from "@lucide/svelte/icons/grip-vertical";
import Pencil from "@lucide/svelte/icons/pencil";
import RefreshCw from "@lucide/svelte/icons/refresh-cw";
import Trash from "@lucide/svelte/icons/trash";
import { DropdownMenu, IconButton, MetadataGrid, Notice, Switch } from "@trakkin/svelte";
import { formatTimestamp } from "@trakkin/svelte/format";
import { dragHandle } from "svelte-dnd-action";
import { fromAction } from "svelte/attachments";
import type { MappingSourceResponse as MappingSource } from "#/lib/api/generated/client.ts";
import { mappingHref } from "#/lib/api/mappings.ts";
import DirectoryRow from "#/lib/components/DirectoryRow.svelte";
import { formatInterval } from "#/lib/presentation/format.ts";
import { sourceStatus } from "#/routes/mappings/sources/source-status.ts";

type Props = {
  source: MappingSource;
  busy: boolean;
  sorting: boolean;
  handleId: string;
  priority?: number;
  reorderable: boolean;
  onToggle: (checked: boolean) => void;
  onRefresh: () => void;
  onEdit: () => void;
  onRemove: () => void;
  onExport: () => void;
};

let { source, busy, sorting, handleId, priority, reorderable, onToggle, onRefresh, onEdit, onRemove, onExport }: Props =
  $props();

const health = $derived(sourceStatus(source));
const disabled = $derived(busy || sorting);
const local = $derived(source.kind === "local");
const records = $derived(BigInt(source.cachedRecords));
const href = $derived(mappingHref({ source: source.id }));

const fields = $derived.by(() => {
  const rows: [string, string, boolean?][] = local
    ? [["Storage", "Application database"]]
    : [
        ["Repository", source.url ?? "\u2014"],
        ["Branch", source.branch ?? "main"],
        [
          "Check interval",
          source.intervalMinutes ? `Every ${formatInterval(source.intervalMinutes)}` : "Only when you ask",
        ],
        ["Last check", formatTimestamp(source.lastCheckedAt, "Never")],
        ["Last successful check", formatTimestamp(source.lastSuccessfulCheckAt, "Never")],
      ];
  rows.push(["Mappings updated", formatTimestamp(source.lastUpdatedAt, "Never")]);
  if (source.enabled && source.nextCheckAt)
    rows.push([source.lastError ? "Next retry" : "Next check", formatTimestamp(source.nextCheckAt)]);
  rows.push(["Revision", source.revision ?? (local ? "No local edits" : "Not downloaded"), !!source.revision]);
  return rows;
});
</script>

<DirectoryRow
  name={source.displayName}
  {href}
  icon={local ? Database : GitFork}
  status={health}
  detailsDisabled={sorting}
>
  {#snippet leading()}
    {#if reorderable}
      <span
        {@attach fromAction(dragHandle)}
        role="button"
        tabindex={busy ? -1 : 0}
        aria-disabled={busy}
        aria-label={`Reorder ${source.displayName}`}
        aria-describedby="mapping-priority-help"
        id={handleId}
        title={`Reorder ${source.displayName} (priority ${priority})`}
        class="-ml-1 flex h-8 min-w-9 shrink-0 touch-none items-center justify-center gap-0.5 rounded-control px-1 text-meta tabular-nums text-text-muted hover:bg-white/5 hover:text-text-primary focus-visible:text-accent aria-disabled:opacity-50"
      >
        <GripVertical
          aria-hidden="true"
          size={14}
        />{priority}
      </span>
    {:else if priority !== undefined}
      <span
        class="min-w-5 text-center text-meta tabular-nums text-text-muted"
        title={`Priority ${priority}`}
      >
        {priority}
      </span>
    {/if}
  {/snippet}
  {#snippet metadata()}
    <span class="shrink-0 tabular-nums">{records.toLocaleString()} {records === 1n ? "mapping" : "mappings"}</span>
    <span aria-hidden="true">&middot;</span>
    {#if local}
      <span class="truncate">Shared across accounts</span>
    {:else}
      <span
        class="truncate"
        title={source.url ?? undefined}
      >
        {source.url}
      </span>
      {#if source.branch}
        <span
          class="hidden min-w-0 max-w-1/3 items-center gap-1 font-mono @xl:flex"
          title={source.branch}
        >
          <GitBranch
            size={12}
            aria-hidden="true"
            class="shrink-0"
          /><span class="truncate">{source.branch}</span>
        </span>
      {/if}
    {/if}
  {/snippet}
  {#snippet actions()}
    <Switch
      aria-label={`Use mappings from ${source.displayName}`}
      checked={source.enabled}
      {disabled}
      onCheckedChange={onToggle}
    />
    <DropdownMenu.Root>
      <DropdownMenu.Trigger {disabled}>
        {#snippet child({ props })}
          <IconButton
            {...props}
            id={`source-actions-${source.id}`}
            size="sm"
            label={`Actions for ${source.displayName}`}
            icon={Ellipsis}
          />
        {/snippet}
      </DropdownMenu.Trigger>
      <DropdownMenu.Content align="end">
        {#if local}
          <DropdownMenu.Item onSelect={() => void goto(href)}>
            <ArrowRight
              aria-hidden="true"
              size={14}
            />View local changes
          </DropdownMenu.Item>
          <DropdownMenu.Item
            {disabled}
            onSelect={onExport}
          >
            <Download
              aria-hidden="true"
              size={14}
            />Export mappings
          </DropdownMenu.Item>
        {:else}
          <DropdownMenu.Item
            disabled={disabled || !source.enabled || health.pending}
            onSelect={onRefresh}
          >
            <RefreshCw
              aria-hidden="true"
              size={14}
            />Check for updates
          </DropdownMenu.Item>
          <DropdownMenu.Item onSelect={onEdit}>
            <Pencil
              aria-hidden="true"
              size={14}
            />Edit source
          </DropdownMenu.Item>
          <DropdownMenu.Item
            tone="danger"
            onSelect={onRemove}
          >
            <Trash
              aria-hidden="true"
              size={14}
            />Remove source
          </DropdownMenu.Item>
        {/if}
      </DropdownMenu.Content>
    </DropdownMenu.Root>
  {/snippet}
  {#snippet details()}
    <MetadataGrid items={fields} />
    {#if source.lastError}
      <Notice tone="warning">
        <p>{source.consecutiveFailures} failed {source.consecutiveFailures === 1 ? "check" : "checks"}</p>
        <p class="mt-1 text-text-secondary">{source.lastError}</p>
        <p class="mt-1 text-meta text-text-muted">
          {source.revision ? "Cached mappings remain available." : "No mappings are available from this source yet."}
        </p>
      </Notice>
    {/if}
  {/snippet}
</DirectoryRow>
