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
  Notice,
  SearchToolbar,
  Select,
  Table,
  UnavailableState,
} from "@trakkin/svelte";
import { formatTimestamp } from "@trakkin/svelte/format";
import { getErrorMessage } from "#/lib/api/client.ts";
import { auditHistory, type AuditEvent } from "#/lib/api/generated/client.ts";
import { latestRequest } from "#/lib/api/latest-request.ts";
import { formatInstant } from "#/lib/presentation/format.ts";
import AdminFrame from "#/routes/admin/AdminFrame.svelte";

const resources = [
  { value: "all", label: "All areas" },
  ...["Authentication", "Configuration", "Mappings", "Providers", "Users"].map((value) => ({
    value,
    label: value,
  })),
];
const outcomes = [
  { value: "all", label: "All outcomes" },
  { value: "success", label: "Successful" },
  { value: "failed", label: "Failed" },
];
const request = latestRequest();
let search = $state("");
let resource = $state("all");
let outcome = $state("all");
let entries = $state.raw<AuditEvent[]>([]);
let selected = $state<AuditEvent>();
let loading = $state(true);
let more = $state(false);
let error = $state("");
const filters = $derived({
  search: search.trim() || undefined,
  resource: resource === "all" ? undefined : resource,
  failed: outcome === "all" ? undefined : outcome === "failed",
});
const filtered = $derived(!!filters.search || !!filters.resource || filters.failed !== undefined);

$effect(() => {
  const delay = filters.search ? 180 : 0;
  const timer = setTimeout(() => void load(), delay);
  return () => {
    clearTimeout(timer);
    request.cancel();
  };
});

async function load(before?: number) {
  const signal = request.start();
  loading = true;
  error = "";
  try {
    const events = await auditHistory({ ...filters, before }, { signal });
    if (signal.aborted) return;
    entries = before ? [...entries, ...events] : events;
    more = events.length === 100;
  } catch (cause) {
    if (!signal.aborted) error = getErrorMessage(cause, "Couldn't load audit history.");
  } finally {
    if (!signal.aborted) loading = false;
  }
}
</script>

<AdminFrame refresh={{ label: "Refresh audit history", loading: loading, onclick: () => void load() }}>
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
  {#if !entries.length && error}<UnavailableState
      title="Audit history unavailable"
      description={error}
      onretry={() => load()}
    />
  {:else if !entries.length && loading}<LoadingState label="Loading audit history&hellip;" />
  {:else if !entries.length && filtered}<NoResults
      title="No matching actions"
      onclear={() => {
        search = "";
        resource = "all";
        outcome = "all";
      }}
    />
  {:else if !entries.length}<EmptyState
      icon={ClipboardList}
      title="No changes recorded yet"
    />
  {:else}
    <div class="page-gutter @container min-h-0 flex-1 space-y-3 overflow-y-auto py-4 sm:py-5">
      <Table label="Administrative actions">
        {#snippet headings()}
          <th>Action</th>
          <th>Outcome</th>
          <th>Target</th>
          <th>Area</th>
          <th>By</th>
          <th>Time</th>
        {/snippet}
        {#each entries as entry (entry.id)}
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
                tone={failed ? "warning" : "success"}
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
      {#if error}<Notice>{error}</Notice>{/if}
      {#if more}<Button
          {loading}
          onclick={() => load(entries.at(-1)?.id)}
        >
          Load older actions
        </Button>{/if}
    </div>
  {/if}
</AdminFrame>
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
        {#snippet description()}{detail.resource} &middot; {formatInstant(detail.occurredAt)}{/snippet}
      </Dialog.Header>
      <Dialog.Body>
        <div class="space-y-5 text-label wrap-anywhere">
          <MetadataGrid
            items={[
              ["By", detail.actor],
              ["Target", detail.target ?? "Instance"],
              ["Outcome", `${detail.status >= 400 ? "Failed" : "Succeeded"} (${detail.status})`],
            ]}
          />
          {#if detail.previousValue != null || detail.newValue != null}
            <dl class="divide-y divide-border-subtle rounded-panel border border-border-subtle">
              <div class="p-3">
                <dt class="text-meta text-text-muted">Before</dt>
                <dd class="select-text font-mono">{detail.previousValue || "Default"}</dd>
              </div>
              <div class="p-3">
                <dt class="text-meta text-text-muted">After</dt>
                <dd class="select-text font-mono">{detail.newValue || "Default"}</dd>
              </div>
            </dl>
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
        </div>
      </Dialog.Body>
    {/if}
  </Dialog.Drawer>
</Dialog.Root>
