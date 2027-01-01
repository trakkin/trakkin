<script lang="ts">
import { resolve } from "$app/paths";
import ClipboardList from "@lucide/svelte/icons/clipboard-list";
import HeartPulse from "@lucide/svelte/icons/heart-pulse";
import {
  Button,
  Chip,
  LoadingState,
  MetadataGrid,
  Notice,
  PageSection,
  Panel,
  UnavailableState,
} from "@trakkin/svelte";
import { formatTimestamp } from "@trakkin/svelte/format";
import { onDestroy, onMount } from "svelte";
import { getErrorMessage } from "#/lib/api/client.ts";
import { getServerOverview, listAuditEvents, type AuditEvent, type Overview } from "#/lib/api/generated/client.ts";
import { latestRequest } from "#/lib/api/latest-request.ts";
import { administration } from "#/lib/components/layout/navigation.ts";
import SectionFrame from "#/lib/components/layout/SectionFrame.svelte";
import { formatBytes, formatUptime } from "#/lib/presentation/format.ts";
import { session } from "#/lib/state/session.ts";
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
    const [server, audit] = await Promise.all([
      getServerOverview({ signal }),
      listAuditEvents({ limit: 5 }, { signal }).catch(() => undefined),
    ]);
    if (signal.aborted) return;
    overview = server;
    recent = audit?.events;
  } catch (cause) {
    if (!signal.aborted) error = getErrorMessage(cause, "Couldn't load the server's status.");
  } finally {
    if (!signal.aborted) loading = false;
  }
}
</script>

{#snippet storage()}
  {#if overview?.totalBytes && overview.availableBytes != null}
    {formatBytes(overview.availableBytes)} free of {formatBytes(overview.totalBytes)}
    <progress
      class="mt-2 block h-1.5 w-full"
      aria-label="Storage used"
      value={overview.totalBytes - overview.availableBytes}
      max={overview.totalBytes}
    ></progress>
  {:else}
    Unavailable
  {/if}
{/snippet}

<SectionFrame
  section={administration}
  refresh={{ label: "Refresh overview", loading, onclick: load }}
>
  {#if error}
    <UnavailableState
      title="Overview unavailable"
      description={error}
      onretry={load}
    />
  {:else if !overview}
    <LoadingState label="Loading overview&hellip;" />
  {:else}
    {const healthy = $derived(overview.databaseBytes != null && overview.workers === overview.runningWorkers)}
    <div class="page-gutter @container min-h-0 flex-1 space-y-(--section-gap) overflow-y-auto py-(--section-gap)">
      <PageSection
        title="Server"
        icon={HeartPulse}
      >
        {#snippet actions()}
          <Button
            size="sm"
            variant="ghost"
            href={resolve("admin/logs")}
          >
            View logs
          </Button>
        {/snippet}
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
        <Panel class="@container p-4">
          <MetadataGrid
            items={[
              ["Background workers", `${overview.runningWorkers} of ${overview.workers} running`],
              [
                `${overview.embedded ? "Embedded" : "External"} PostgreSQL`,
                overview.databaseBytes == null
                  ? "Unavailable"
                  : `Connected \u00b7 ${formatBytes(overview.databaseBytes)}`,
              ],
              ["Data volume", storage],
            ]}
          />
        </Panel>
        {#if $session?.authenticationDisabled}
          <Notice tone="warning">Sign-in is off. Anyone who can reach this server has administrator access.</Notice>
        {/if}
        {#if overview.pendingRestart}<Notice tone="warning">Restart Trakkin to apply your network changes.</Notice>{/if}
        {#each overview.attention as title}<Notice tone="warning">{title}</Notice>{/each}
      </PageSection>

      <Maintenance
        {overview}
        {loading}
        onrefresh={load}
      />

      <PageSection
        title="Recent changes"
        icon={ClipboardList}
      >
        {#snippet actions()}
          <Button
            size="sm"
            variant="ghost"
            href={resolve("admin/audit")}
          >
            View audit history
          </Button>
        {/snippet}
        <ol class="divide-y divide-border-subtle">
          {#each recent ?? [] as entry (entry.id)}
            <li class="flex flex-wrap items-center justify-between gap-2 py-2 text-meta">
              <div class="min-w-0 wrap-anywhere">
                <span class="text-label font-medium">{entry.action}</span>
                {#if entry.status >= 400}<span class="text-danger">Failed</span>{/if}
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
              {recent ? "No changes recorded." : "Audit history unavailable."}
            </li>
          {/each}
        </ol>
      </PageSection>
    </div>
  {/if}
</SectionFrame>
