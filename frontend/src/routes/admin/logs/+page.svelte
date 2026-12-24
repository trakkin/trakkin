<script lang="ts">
import { page } from "$app/state";
import ArrowDownToLine from "@lucide/svelte/icons/arrow-down-to-line";
import Download from "@lucide/svelte/icons/download";
import ScrollText from "@lucide/svelte/icons/scroll-text";
import {
  Button,
  Chip,
  EmptyState,
  FilterSwitch,
  IconButton,
  LoadingState,
  NoResults,
  Notice,
  SearchToolbar,
  Select,
  UnavailableState,
} from "@trakkin/svelte";
import { onDestroy, onMount, tick } from "svelte";
import { getErrorMessage } from "#/lib/api/client.ts";
import { downloadLogs, listLogs, type LogEntryResponse as LogEntry } from "#/lib/api/generated/client.ts";
import { latestRequest } from "#/lib/api/latest-request.ts";
import { streamLogs } from "#/lib/api/logs.ts";
import {
  inlineFields,
  levelClass,
  logJson,
  logTimestamp,
  messageFor,
  searchableText,
} from "#/lib/presentation/logs.ts";
import AdminFrame from "#/routes/admin/AdminFrame.svelte";

const levelItems = [
  { label: "All levels", value: "ALL" },
  { label: "Error", value: "ERROR" },
  { label: "Warning", value: "WARN" },
  { label: "Info", value: "INFO" },
  { label: "Debug", value: "DEBUG" },
  { label: "Trace", value: "TRACE" },
];
const pageSize = 200;
const maximumLoadedEntries = 5_000;

let entries = $state<LogEntry[]>([]);
let loading = $state(true);
let reloading = $state(false);
let loadingOlder = $state(false);
let errorMessage = $state("");
let downloading = $state(false);
let downloadController: AbortController | undefined;
let downloadUrl: string | undefined;
let searchQuery = $state(page.url.searchParams.get("request") ?? "");
let levelFilter = $state("ALL");
let live = $state(true);
let liveStatus = $state<"connecting" | "live" | "paused" | "reconnecting">("connecting");
let hasMoreBefore = $state(false);
let lastUpdatedAt = $state<Date | null>(null);
let logViewport = $state<HTMLDivElement>();
let showLatest = $state(false);
const refreshRequest = latestRequest();
const historyRequest = latestRequest();
let stopStream: (() => void) | undefined;
let mounted = false;

let normalizedSearch = $derived(searchQuery.trim().toLocaleLowerCase());
let filteredEntries = $derived(
  entries.filter((entry) => {
    if (levelFilter !== "ALL" && entry.level.toUpperCase() !== levelFilter) return false;
    if (!normalizedSearch) return true;
    return searchableText(entry).includes(normalizedSearch);
  }),
);

onMount(() => {
  mounted = true;
  void refreshLogs();
});

onDestroy(() => {
  mounted = false;
  refreshRequest.cancel();
  historyRequest.cancel();
  downloadController?.abort();
  if (downloadUrl) URL.revokeObjectURL(downloadUrl);
  stopStreaming();
});

async function downloadDiagnostics() {
  if (downloading) return;
  downloading = true;
  errorMessage = "";
  const controller = new AbortController();
  downloadController = controller;
  try {
    const response = await downloadLogs({ signal: controller.signal });
    const content = await response.blob();
    if (controller.signal.aborted) return;
    if (downloadUrl) URL.revokeObjectURL(downloadUrl);
    downloadUrl = URL.createObjectURL(content);
    const anchor = document.createElement("a");
    anchor.href = downloadUrl;
    anchor.download = "trakkin.logs.jsonl";
    anchor.click();
  } catch (error) {
    if (!controller.signal.aborted) errorMessage = getErrorMessage(error, "Could not download logs.");
  } finally {
    downloading = false;
    if (downloadController === controller) downloadController = undefined;
  }
}

async function refreshLogs() {
  const signal = refreshRequest.start();
  const followLatest = entries.length === 0 || isNearLatest();
  stopStreaming();
  historyRequest.cancel();
  loadingOlder = false;
  if (entries.length === 0) loading = true;
  else reloading = true;
  errorMessage = "";
  try {
    const result = await listLogs({ limit: pageSize }, { signal });
    if (signal.aborted) return;
    entries = result.entries;
    hasMoreBefore = result.hasMoreBefore;
    lastUpdatedAt = new Date();
    loading = false;
    reloading = false;
    await tick();
    if (!signal.aborted && followLatest) scrollToLatest();
  } catch (error) {
    if (!signal.aborted) errorMessage = getErrorMessage(error, "Could not load logs.");
  } finally {
    if (!signal.aborted) {
      loading = false;
      reloading = false;
      if (mounted && live) startStreaming();
    }
  }
}

async function loadOlderLogs() {
  const before = entries[0]?.cursor;
  if (!before || reloading || loadingOlder || !hasMoreBefore) return;
  const previousScrollHeight = logViewport?.scrollHeight ?? 0;
  loadingOlder = true;
  errorMessage = "";
  const signal = historyRequest.start();
  try {
    const result = await listLogs({ before, limit: pageSize }, { signal });
    if (signal.aborted) return;
    const knownCursors = new Set(entries.map((entry) => entry.cursor));
    entries = [...result.entries.filter((entry) => !knownCursors.has(entry.cursor)), ...entries];
    hasMoreBefore = result.hasMoreBefore;
    await tick();
    if (!signal.aborted && logViewport) logViewport.scrollTop += logViewport.scrollHeight - previousScrollHeight;
  } catch (error) {
    if (!signal.aborted) errorMessage = getErrorMessage(error, "Could not load older logs.");
  } finally {
    if (!signal.aborted) loadingOlder = false;
  }
}

function startStreaming() {
  stopStreaming();
  if (!mounted || !live) return;
  liveStatus = "connecting";
  stopStream = streamLogs(entries.at(-1)?.cursor, {
    onEntry: (entry) => void appendStreamEntry(entry),
    onError: () => (liveStatus = "reconnecting"),
    onOpen: () => (liveStatus = "live"),
    onReset: () => void refreshLogs(),
  });
}

function stopStreaming() {
  stopStream?.();
  stopStream = undefined;
}

async function appendStreamEntry(entry: LogEntry) {
  if (entries.some((existing) => existing.cursor === entry.cursor)) return;
  const followLatest = isNearLatest();
  const nextEntries = [...entries, entry];
  if (nextEntries.length > maximumLoadedEntries) {
    entries = nextEntries.slice(-maximumLoadedEntries);
    hasMoreBefore = true;
  } else {
    entries = nextEntries;
  }
  lastUpdatedAt = new Date();
  await tick();
  if (followLatest) scrollToLatest();
}

function setLive(enabled: boolean) {
  live = enabled;
  if (enabled) startStreaming();
  else {
    stopStreaming();
    liveStatus = "paused";
  }
}

function isNearLatest(): boolean {
  if (!logViewport) return true;
  return logViewport.scrollHeight - logViewport.scrollTop - logViewport.clientHeight < 48;
}

function scrollToLatest() {
  if (logViewport) logViewport.scrollTop = logViewport.scrollHeight;
  showLatest = false;
}

function copyLogs(event: ClipboardEvent) {
  if (event.target instanceof HTMLElement && event.target.closest("input, textarea, [contenteditable]")) return;
  const selection = window.getSelection();
  if (
    !event.clipboardData ||
    !logViewport ||
    !selection ||
    selection.isCollapsed ||
    !logViewport.contains(selection.anchorNode) ||
    !logViewport.contains(selection.focusNode)
  )
    return;
  const ranges = Array.from({ length: selection.rangeCount }, (_, index) => selection.getRangeAt(index));
  const rows = [...logViewport.querySelectorAll("article")];
  const selected = filteredEntries.filter((_, index) => {
    const row = rows[index];
    if (!row) return false;
    return ranges.some((range) => {
      if (!range.intersectsNode(row)) return false;
      const contents = document.createRange();
      contents.selectNodeContents(row);
      const overlap = range.cloneRange();
      if (overlap.compareBoundaryPoints(Range.START_TO_START, contents) < 0) {
        overlap.setStart(contents.startContainer, contents.startOffset);
      }
      if (overlap.compareBoundaryPoints(Range.END_TO_END, contents) > 0) {
        overlap.setEnd(contents.endContainer, contents.endOffset);
      }
      return overlap.toString().length > 0;
    });
  });
  if (!selected.length) return;
  const text = selected.map(logJson).join("\n");
  event.clipboardData.setData("text/plain", `${text}\n`);
  event.preventDefault();
}

function entryKey(entry: LogEntry, index: number): string {
  return entry.cursor || `${entry.timestamp}:${entry.target}:${index}`;
}

const streamLabels = {
  live: "Live",
  paused: "Paused",
  connecting: "Connecting\u2026",
  reconnecting: "Reconnecting\u2026",
};
const streamTones = { live: "success", paused: "neutral", connecting: "info", reconnecting: "warning" } as const;
</script>

<svelte:window oncopy={copyLogs} />

<AdminFrame refresh={{ label: "Refresh logs", busy: loading || reloading, onclick: refreshLogs }}>
  <SearchToolbar
    label="Log filters"
    searchLabel="Search logs"
    clearLabel="Clear log search"
    placeholder="Search message, source, or context"
    bind:value={searchQuery}
  >
    {#snippet filters()}
      <Select
        ariaLabel="Log level filter"
        class="min-w-0 flex-1 sm:w-44 sm:flex-none"
        items={levelItems}
        onValueChange={(value) => (levelFilter = value)}
        triggerClass="w-full"
        value={levelFilter}
      />
      <FilterSwitch
        label="Live updates"
        ariaLabel="Live log updates"
        checked={live}
        onCheckedChange={setLive}
      />
    {/snippet}
  </SearchToolbar>

  <div class="page-gutter flex min-h-0 flex-1 flex-col py-4 sm:py-5">
    {#if loading}
      <LoadingState label="Loading logs&hellip;" />
    {:else if errorMessage && entries.length === 0}
      <UnavailableState
        title="Logs unavailable"
        message={errorMessage}
        retry={refreshLogs}
      />
    {:else}
      <section
        aria-label="Runtime logs"
        class="@container flex min-h-0 flex-1 flex-col overflow-hidden rounded-panel border border-border-strong bg-surface-panel"
      >
        {#if errorMessage}<Notice banner>{errorMessage}</Notice>{/if}
        {#if hasMoreBefore}
          <div class="flex h-10 shrink-0 items-center justify-center border-b border-border-subtle">
            <Button
              loading={loadingOlder}
              onclick={() => void loadOlderLogs()}
              size="sm"
              variant="ghost"
            >
              Load older logs
            </Button>
          </div>
        {/if}
        {#if !filteredEntries.length && (normalizedSearch || levelFilter !== "ALL")}
          <NoResults
            fill
            title="No matching logs"
            onclear={() => {
              searchQuery = "";
              levelFilter = "ALL";
            }}
          />
        {:else if !filteredEntries.length}
          <EmptyState
            fill
            icon={ScrollText}
            title="No logs yet"
          />
        {:else}
          <div
            class="min-h-0 flex-1 overflow-auto"
            role="feed"
            onscroll={() => (showLatest = !isNearLatest())}
            bind:this={logViewport}
          >
            {#each filteredEntries as entry, index (entryKey(entry, index))}
              {const message = $derived(messageFor(entry))}
              {const stamp = $derived(logTimestamp(entry.timestamp))}
              <article
                aria-label={`${entry.level} log: ${message}`}
                class="interactive-row flex h-8 w-max min-w-full items-center gap-2 whitespace-nowrap border-b border-border-subtle px-2.5 font-mono text-meta last:border-b-0 @xl:gap-3 @xl:px-4"
              >
                <time
                  class="shrink-0 text-text-muted"
                  datetime={entry.timestamp}
                  title={entry.timestamp}
                >
                  <span class="hidden @xl:inline">{stamp.date}</span>{stamp.time}<span class="hidden @lg:inline">
                    {stamp.precision}
                  </span>
                </time>
                <span class="w-10 shrink-0 font-[650] {levelClass(entry.level)}">
                  {entry.level}
                </span>
                <span class="shrink-0 text-text-muted @max-2xl:order-1">{entry.target}:</span>
                <span class="shrink-0 text-text-primary">{message}</span>
                {#each inlineFields(entry) as [name, value]}
                  <span class="shrink-0 text-text-muted @max-2xl:order-2">
                    {name}=<span class="text-text-secondary">{value}</span>
                  </span>
                {/each}
              </article>
            {/each}
          </div>
        {/if}
        <footer
          class="flex min-h-10 shrink-0 items-center justify-between gap-2 border-t border-border-subtle bg-surface-raised/40 px-2.5 py-1 @xl:px-4"
        >
          <span
            aria-live="polite"
            class="text-meta text-text-muted"
          >
            {filteredEntries.length}
            of {entries.length} events
            {#if hasMoreBefore}
              &middot; more retained
            {/if}
          </span>
          <div class="control-group shrink-0">
            <Chip
              size="xs"
              status
              tone={streamTones[liveStatus]}
              title={lastUpdatedAt ? `Last update: ${lastUpdatedAt.toLocaleTimeString()}` : undefined}
            >
              {streamLabels[liveStatus]}
            </Chip>
            {#if showLatest && logViewport}<IconButton
                label="Jump to latest logs"
                size="xs"
                onclick={scrollToLatest}
                icon={ArrowDownToLine}
              />{/if}
            <IconButton
              onclick={downloadDiagnostics}
              loading={downloading}
              label="Download diagnostic logs"
              size="xs"
              icon={Download}
            />
          </div>
        </footer>
      </section>
    {/if}
  </div>
</AdminFrame>
