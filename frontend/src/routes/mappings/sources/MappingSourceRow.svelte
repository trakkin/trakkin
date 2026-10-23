<script lang="ts">
import type { MappingSourceResponse as MappingSource } from "$/lib/api/generated/client";
import DirectoryRow from "$/lib/components/DirectoryRow.svelte";
import { formatInterval, formatTimestamp } from "$/lib/presentation/format";
import { sourceStatus } from "$/routes/mappings/sources/source-status";
import { goto } from "$app/navigation";
import { resolve } from "$app/paths";
import {
  ArrowDown,
  ArrowRight,
  ArrowUp,
  Database,
  Download,
  Ellipsis,
  GitBranch,
  GitFork,
  Pencil,
  RefreshCw,
  Trash,
} from "@lucide/svelte";
import { DropdownMenu, IconButton, MetadataGrid, Notice, Switch } from "@trakkin/svelte";

type Props = {
  source: MappingSource;
  busy: boolean;
  priority?: number;
  last: boolean;
  onToggle: (checked: boolean) => void;
  onMove: (offset: number) => void;
  onRefresh: () => void;
  onEdit: () => void;
  onRemove: () => void;
  onExport: () => void;
};

let { source, busy, priority, last, onToggle, onMove, onRefresh, onEdit, onRemove, onExport }: Props = $props();

const health = $derived(sourceStatus(source));
const local = $derived(source.kind === "local");
const records = $derived(BigInt(source.cachedRecords));
const href = $derived(resolve(`/mappings?source=${encodeURIComponent(source.id)}`));

const fields = $derived.by(() => {
  const rows: [string, string, boolean?][] = local
    ? [["Storage", "Application database"]]
    : [
        ["Repository", source.url ?? "\u2014"],
        ["Branch", source.branch ?? "main"],
        ["Check interval", source.intervalMinutes ? `Every ${formatInterval(source.intervalMinutes)}` : "\u2014"],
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
>
  {#snippet leading()}
    {#if priority !== undefined}
      <span
        class="min-w-5 text-center text-meta tabular-nums text-text-muted"
        title={`Priority ${priority}`}>{priority}</span
      >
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
        title={source.url ?? undefined}>{source.url}</span
      >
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
      disabled={busy}
      onCheckedChange={onToggle}
    />
    <DropdownMenu.Root>
      <DropdownMenu.Trigger disabled={busy}>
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
        {#if priority !== undefined}
          <DropdownMenu.Item
            disabled={busy || priority === 1}
            onSelect={() => onMove(-1)}
            ><ArrowUp
              aria-hidden="true"
              size={14}
            />Move up</DropdownMenu.Item
          >
          <DropdownMenu.Item
            disabled={busy || last}
            onSelect={() => onMove(1)}
            ><ArrowDown
              aria-hidden="true"
              size={14}
            />Move down</DropdownMenu.Item
          >
        {/if}
        {#if local}
          <DropdownMenu.Item onSelect={() => void goto(href)}
            ><ArrowRight
              aria-hidden="true"
              size={14}
            />View local changes</DropdownMenu.Item
          >
          <DropdownMenu.Item
            disabled={busy}
            onSelect={onExport}
            ><Download
              aria-hidden="true"
              size={14}
            />Export mappings</DropdownMenu.Item
          >
        {:else}
          <DropdownMenu.Item
            disabled={busy || !source.enabled || health.pending}
            onSelect={onRefresh}
            ><RefreshCw
              aria-hidden="true"
              size={14}
            />Check for updates</DropdownMenu.Item
          >
          <DropdownMenu.Item onSelect={onEdit}
            ><Pencil
              aria-hidden="true"
              size={14}
            />Edit source</DropdownMenu.Item
          >
          <DropdownMenu.Item
            tone="danger"
            onSelect={onRemove}
            ><Trash
              aria-hidden="true"
              size={14}
            />Remove source</DropdownMenu.Item
          >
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
