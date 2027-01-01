<script lang="ts">
import { resolve } from "$app/paths";
import Activity from "@lucide/svelte/icons/activity";
import ClipboardList from "@lucide/svelte/icons/clipboard-list";
import Database from "@lucide/svelte/icons/database";
import HeartPulse from "@lucide/svelte/icons/heart-pulse";
import { Button, Chip, LoadingState, Notice, UnavailableState } from "@trakkin/svelte";
import { formatTimestamp } from "@trakkin/svelte/format";
import { onDestroy, onMount } from "svelte";
import { getErrorMessage } from "#/lib/api/client.ts";
import { auditHistory, serverOverview, type AuditEvent, type Overview } from "#/lib/api/generated/client.ts";
import { latestRequest } from "#/lib/api/latest-request.ts";
import { formatBytes, formatUptime } from "#/lib/presentation/format.ts";
import { session } from "#/lib/state/session.ts";
import AdminFrame from "#/routes/admin/AdminFrame.svelte";
import AdminSection from "#/routes/admin/AdminSection.svelte";
import Maintenance from "#/routes/admin/Maintenance.svelte";

const request = latestRequest();
let overview = $state<Overview>();
let recent = $state.raw<AuditEvent[]>();
let loading = $state(false);
let error = $state("");

onMount(() => void load());

onDestroy(request.cancel);

async function load() {
  const signal = request.start();
  loading = true;
  error = "";
  try {
    const loaded = await Promise.all([
      serverOverview({ signal }),
      auditHistory({ limit: 5 }, { signal }).catch(() => undefined),
    ]);
    if (!signal.aborted) [overview, recent] = loaded;
  } catch (cause) {
    if (!signal.aborted) error = getErrorMessage(cause, "Couldn't load the server's status.");
  } finally {
    if (!signal.aborted) loading = false;
  }
}
</script>

<AdminFrame refresh={{ label: "Refresh overview", loading: loading, onclick: load }}>
  {#if error}<UnavailableState
      title="Overview unavailable"
      description={error}
      onretry={load}
    />
  {:else if !overview}<LoadingState label="Loading overview&hellip;" />
  {:else}
    {const healthy = $derived(overview.databaseBytes != null && overview.workers === overview.runningWorkers)}
    <div class="page-gutter @container min-h-0 flex-1 space-y-7 overflow-y-auto py-4 sm:py-5">
      <AdminSection
        title="Server"
        icon={HeartPulse}
      >
        {#snippet actions()}<Button
            size="sm"
            variant="ghost"
            href={resolve("admin/logs")}
          >
            View logs
          </Button>{/snippet}
        <div class="flex flex-wrap items-center gap-3">
          <Chip
            tone={healthy ? "success" : "warning"}
            status
          >
            {healthy ? "Server healthy" : "Server needs attention"}
          </Chip>
          <span class="text-label font-semibold">Trakkin {overview.version}</span>
          <span class="text-meta text-text-muted">Up for {formatUptime(overview.uptimeSeconds)}</span>
        </div>
        <dl
          class="grid gap-4 rounded-panel border border-border-subtle bg-surface-panel p-4 @md:grid-cols-2 @3xl:grid-cols-3"
        >
          <div class="space-y-1">
            <dt class="flex items-center gap-2 text-meta text-text-muted">
              <Activity
                size={15}
                aria-hidden="true"
              />Background workers
            </dt>
            <dd class="text-label font-medium">{overview.runningWorkers} of {overview.workers} running</dd>
          </div>
          <div class="space-y-1">
            <dt class="flex items-center gap-2 text-meta text-text-muted">
              <Database
                size={15}
                aria-hidden="true"
              />{overview.embedded ? "Embedded" : "External"} PostgreSQL
            </dt>
            <dd class="text-label font-medium">
              {overview.databaseBytes == null
                ? "Unavailable"
                : `Connected \u00b7 ${formatBytes(overview.databaseBytes)}`}
            </dd>
          </div>
          <div class="space-y-1 @md:col-span-2 @3xl:col-span-1">
            <dt class="text-meta text-text-muted">Data volume</dt>
            <dd class="text-label font-medium">
              {#if overview.totalBytes && overview.availableBytes != null}
                {formatBytes(overview.availableBytes)} free of {formatBytes(overview.totalBytes)}
                <progress
                  class="mt-2 block h-1.5 w-full"
                  aria-label="Storage used"
                  value={overview.totalBytes - overview.availableBytes}
                  max={overview.totalBytes}
                ></progress>
              {:else}Unavailable{/if}
            </dd>
          </div>
        </dl>
        {#if $session?.authenticationDisabled}<Notice tone="warning">
            Sign-in is off. Anyone who can reach this server has administrator access.
          </Notice>{/if}
        {#if overview.pendingRestart}<Notice tone="warning">Restart Trakkin to apply your network changes.</Notice>{/if}
        {#each overview.attention as title}<Notice tone="warning">{title}</Notice>{/each}
      </AdminSection>

      <Maintenance
        {overview}
        {loading}
        onrefresh={load}
      />

      <AdminSection
        title="Recent changes"
        icon={ClipboardList}
      >
        {#snippet actions()}<Button
            size="sm"
            variant="ghost"
            href={resolve("admin/audit")}
          >
            View audit history
          </Button>{/snippet}
        <ol class="divide-y divide-border-subtle">
          {#each recent ?? [] as entry (entry.id)}
            <li class="flex flex-wrap items-center justify-between gap-2 py-2 text-meta">
              <div class="min-w-0 wrap-anywhere">
                <span class="text-label font-medium">{entry.action}</span>
                {#if entry.status >= 400}<span class="text-warning">Failed</span>{/if}
                <p class="text-text-muted">{entry.actor}{entry.target ? ` \u00b7 ${entry.target}` : ""}</p>
              </div>
              <time
                class="text-text-muted"
                datetime={new Date(entry.occurredAt).toISOString()}
              >
                {formatTimestamp(entry.occurredAt)}
              </time>
            </li>
          {:else}
            <li class="text-meta text-text-muted">
              {recent ? "No changes recorded yet." : "Audit history unavailable."}
            </li>
          {/each}
        </ol>
      </AdminSection>
    </div>
  {/if}
</AdminFrame>
