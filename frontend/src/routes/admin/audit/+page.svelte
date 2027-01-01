<script lang="ts">
import { resolve } from "$app/paths";
import ClipboardList from "@lucide/svelte/icons/clipboard-list";
import ScrollText from "@lucide/svelte/icons/scroll-text";
import {
  Button,
  Chip,
  CopyButton,
  Dialog,
  EmptyState,
  LoadingState,
  MetadataGrid,
  NoResults,
  SearchToolbar,
  Select,
  Table,
  UnavailableState,
} from "@trakkin/svelte";
import { formatTimestamp } from "@trakkin/svelte/format";
import { listAuditEvents, type AuditEvent } from "#/lib/api/generated/client.ts";
import { administration } from "#/lib/components/layout/navigation.ts";
import SectionFrame from "#/lib/components/layout/SectionFrame.svelte";
import ResultsFooter from "#/lib/components/ResultsFooter.svelte";
import { PagedResults } from "#/lib/state/paged-results.svelte.ts";

const resources = [
  { value: "all", label: "All areas" },
  ...["Authentication", "Configuration", "Mappings", "Providers", "Users"].map((value) => ({
    value,
    label: value,
  })),
];
const outcomes = [
  { value: "all", label: "All outcomes" },
  { value: "success", label: "Succeeded" },
  { value: "failed", label: "Failed" },
];
const audit = new PagedResults<AuditEvent, number>("Couldn't load audit history.");
let revision = $state(0);
let query = $state("");
let search = $state("");
let resource = $state("all");
let outcome = $state("all");
let selected = $state<AuditEvent>();
const filters = $derived({
  search: query || undefined,
  resource: resource === "all" ? undefined : resource,
  failed: outcome === "all" ? undefined : outcome === "failed",
});
const filtered = $derived(!!filters.search || !!filters.resource || filters.failed !== undefined);

$effect(() => {
  const value = search.trim();
  if (!value) {
    query = "";
    return;
  }
  const timer = setTimeout(() => (query = value), 180);
  return () => clearTimeout(timer);
});

$effect(() => {
  void revision;
  const current = filters;
  audit.start(async (cursor, signal) => {
    const { events, nextCursor } = await listAuditEvents({ ...current, cursor }, { signal });
    return { items: events, nextCursor };
  });
});
</script>

<SectionFrame
  section={administration}
  refresh={{ label: "Refresh audit history", loading: audit.loading, onclick: () => revision++ }}
>
  <SearchToolbar
    label="Audit filters"
    searchLabel="Search audit history"
    placeholder="Search by name, action, target or request ID"
    bind:value={search}
  >
    {#snippet filters()}
      <Select
        ariaLabel="Audit area"
        items={resources}
        bind:value={resource}
        class="min-w-0 flex-1 sm:w-44 sm:flex-none"
      />
      <Select
        ariaLabel="Outcome"
        items={outcomes}
        bind:value={outcome}
        class="min-w-0 flex-1 sm:w-40 sm:flex-none"
      />
    {/snippet}
  </SearchToolbar>
  {#if !audit.items.length && audit.error}
    <UnavailableState
      title="Audit history unavailable"
      description={audit.error}
      onretry={() => audit.load()}
    />
  {:else if !audit.items.length && audit.loading}
    <LoadingState label="Loading audit history&hellip;" />
  {:else if !audit.items.length && filtered}
    <NoResults
      title="No matching actions"
      onclear={() => {
        search = "";
        resource = "all";
        outcome = "all";
      }}
    />
  {:else if !audit.items.length}
    <EmptyState
      icon={ClipboardList}
      title="No changes recorded"
    />
  {:else}
    <div class="page-gutter @container min-h-0 flex-1 space-y-3 overflow-y-auto py-(--section-gap)">
      <Table label="Administrative actions">
        {#snippet headings()}
          <th>Action</th>
          <th>Outcome</th>
          <th>Target</th>
          <th>Area</th>
          <th>By</th>
          <th>Time</th>
        {/snippet}
        {#each audit.items as entry (entry.id)}
          {const failed = $derived(entry.status >= 400)}
          <tr>
            <td>
              <button
                class="block max-w-64 cursor-pointer truncate text-left font-medium hover:underline"
                title={entry.action}
                onclick={() => (selected = entry)}
              >
                {entry.action}
              </button>
            </td>
            <td>
              <Chip
                size="xs"
                tone={failed ? "danger" : "success"}
                status
              >
                {failed ? "Failed" : "Succeeded"}
              </Chip>
            </td>
            <td
              class="max-w-64 truncate text-meta text-text-muted"
              title={entry.target ?? undefined}
            >
              {entry.target ?? "Instance"}
            </td>
            <td>{entry.resource}</td>
            <td
              class="max-w-40 truncate"
              title={entry.actor}
            >
              {entry.actor}
            </td>
            <td class="text-meta text-text-muted">
              <time datetime={new Date(entry.occurredAt).toISOString()}>{formatTimestamp(entry.occurredAt)}</time>
            </td>
          </tr>
        {/each}
      </Table>
      <ResultsFooter
        results={audit}
        loadingLabel="Loading audit history&hellip;"
        moreLabel="Load older actions"
      />
    </div>
  {/if}
</SectionFrame>
<Dialog.Root
  open={!!selected}
  onOpenChange={(open) => {
    if (!open) selected = undefined;
  }}
>
  <Dialog.Drawer>
    {#if selected}
      {const detail = $derived(selected)}
      <Dialog.Header
        title={detail.action}
        closeLabel="Close audit details"
        onclose={() => (selected = undefined)}
      >
        {#snippet description()}{detail.resource} &middot; {formatTimestamp(detail.occurredAt)}{/snippet}
      </Dialog.Header>
      <Dialog.Body class="space-y-(--section-gap) text-label wrap-anywhere">
        <MetadataGrid
          items={[
            ["By", detail.actor],
            ["Target", detail.target ?? "Instance"],
            ["Outcome", `${detail.status >= 400 ? "Failed" : "Succeeded"} (${detail.status})`],
          ]}
        />
        {#if detail.previousValue != null || detail.newValue != null}
          <MetadataGrid
            items={[
              ["Before", detail.previousValue || "Default", true],
              ["After", detail.newValue || "Default", true],
            ]}
          />
        {/if}
        {#if detail.requestId}
          <div>
            <p class="text-meta text-text-muted">Request ID</p>
            <div class="flex items-center gap-2">
              <code class="min-w-0 select-all text-meta">{detail.requestId}</code>
              <CopyButton
                iconOnly
                label="Copy request ID"
                value={detail.requestId}
              />
            </div>
          </div>
          <Button
            icon={ScrollText}
            href={resolve("admin/logs") + "?request=" + encodeURIComponent(detail.requestId)}
          >
            View related logs
          </Button>
        {/if}
      </Dialog.Body>
    {/if}
  </Dialog.Drawer>
</Dialog.Root>
