<script lang="ts">
import Archive from "@lucide/svelte/icons/archive";
import RefreshCw from "@lucide/svelte/icons/refresh-cw";
import { Button, Chip, IconButton, Notice, Table } from "@trakkin/svelte";
import { onMount } from "svelte";
import { getErrorMessage } from "#/lib/api/client.ts";
import { listBackups, startBackup, type BackupRun } from "#/lib/api/generated/client.ts";
import { formatBytes, formatTimestamp } from "#/lib/presentation/format.ts";
import AdminSection from "#/routes/admin/AdminSection.svelte";
import { backupUnavailable } from "#/routes/admin/backups.ts";
import { setting, type SectionProps } from "#/routes/admin/configuration/options.ts";
import OptionsForm from "#/routes/admin/configuration/OptionsForm.svelte";
import SettingRow from "#/routes/admin/configuration/SettingRow.svelte";

let { settings, busy, onsave }: SectionProps = $props();
let runs = $state.raw<BackupRun[]>([]);
let loading = $state(false);
let dirty = $state(false);
let error = $state("");
let timer: ReturnType<typeof setTimeout>;
const controller = new AbortController();
const running = $derived(runs.some((run) => !run.finishedAt));
const destination = $derived(setting(settings.options, "BACKUP_DESTINATION").value);
const encrypted = $derived(
  setting(settings.options, "BACKUP_RECIPIENT").value || runs.some((run) => run.encrypted && !run.removed),
);

async function refresh(start = false) {
  if (loading) return;
  clearTimeout(timer);
  loading = true;
  error = "";
  try {
    if (start) await startBackup();
    runs = await listBackups({ signal: controller.signal });
    if (running && !controller.signal.aborted) timer = setTimeout(() => void refresh(), 3000);
  } catch (cause) {
    error = getErrorMessage(cause, start ? "Could not start backup." : "Could not load backups.");
  } finally {
    loading = false;
  }
}

onMount(() => {
  if (settings.backupsAvailable) void refresh();
  return () => {
    clearTimeout(timer);
    controller.abort();
  };
});
</script>

<AdminSection
  title="Catalog recovery"
  icon={Archive}
  id="catalog-recovery"
>
  <OptionsForm
    options={settings.options}
    {busy}
    {onsave}
    fields={[
      {
        key: "RECOVERY_RETENTION_DAYS",
        label: "History to keep in days",
        description:
          "Keep recoverable entry versions and library checkpoints for at least this many days. The default is 30.",
      },
    ]}
  />
</AdminSection>

<AdminSection
  title="Backups"
  icon={Archive}
  id="backups"
>
  {#snippet actions()}
    {#if settings.backupsAvailable}
      <Button
        size="sm"
        disabled={!destination || dirty || busy || loading || running}
        onclick={() => void refresh(true)}
      >
        {running ? "Backing up\u2026" : "Back up now"}
      </Button>
    {/if}
  {/snippet}
  {#if settings.backupsAvailable}
    <OptionsForm
      bind:dirty
      options={settings.options}
      {busy}
      {onsave}
      fields={[
        {
          key: "BACKUP_ENABLED",
          label: "Scheduled backups",
          toggle: true,
          description: "Backups include the database, installed providers and encryption keys.",
        },
        {
          key: "BACKUP_SCHEDULE",
          label: "Schedule (UTC)",
          description: "Use a five-field cron expression. The default runs daily at 03:00 UTC.",
        },
        {
          key: "BACKUP_DESTINATION",
          label: "Destination",
          placeholder: "/backups",
          description:
            "Choose a writable folder outside Trakkin's data directory. In Docker, use the path inside the container.",
        },
        {
          key: "BACKUP_RETENTION_COUNT",
          label: "Archives to keep",
          description: "Keep the most recent backups. Use 0 for no limit.",
        },
        {
          key: "BACKUP_RETENTION_DAYS",
          label: "Maximum age in days",
          description:
            "Older backups are removed after a successful run. The latest backup is always kept. Use 0 for no age limit.",
        },
        {
          key: "BACKUP_RECIPIENT",
          label: "Encryption recipient",
          placeholder: "age1pq1\u2026",
          warning: (value) => (value ? undefined : "Unencrypted"),
          description:
            "Enter the public key from age-keygen -pq. Keep the private key separately for restores. Without encryption, anyone with the archive can read your credentials.",
        },
      ]}
    />
    {#if encrypted}
      <SettingRow
        label="Restore identity"
        variable="TRAKKIN_APP_BACKUP_IDENTITY"
        description="Set this variable to the path of your private key file before restoring an encrypted backup."
      >
        <code class="select-all text-meta">trakkin restore-backup ARCHIVE DIRECTORY</code>
      </SettingRow>
    {/if}
    <div class="flex items-center gap-2">
      <h3 class="text-label font-medium">Recent backups</h3>
      <IconButton
        size="sm"
        icon={RefreshCw}
        label="Refresh backups"
        disabled={loading}
        onclick={() => void refresh()}
      />
    </div>
    {#if error}<Notice>{error}</Notice>{/if}
    {#if runs.length}
      <Table
        label="Recent backups"
        viewportClass="max-h-80"
      >
        {#snippet headings()}
          <th>Started</th>
          <th>Status</th>
          <th>Started by</th>
          <th>Size</th>
          <th>Archive</th>
        {/snippet}
        {#each runs as run (run.id)}
          <tr>
            <td class="text-meta text-text-muted">
              <time datetime={new Date(run.startedAt).toISOString()}>{formatTimestamp(run.startedAt)}</time>
            </td>
            <td>
              <Chip
                size="xs"
                status
                tone={run.error ? "warning" : run.removed ? "neutral" : run.finishedAt ? "success" : "info"}
              >
                {run.error ? "Failed" : run.removed ? "Removed" : run.finishedAt ? "Verified" : "Running"}
              </Chip>
              {#if run.error}<span class="ml-2 text-meta text-warning">{run.error}</span>{/if}
            </td>
            <td>{run.actor}</td>
            <td class="tabular-nums">{run.sizeBytes ? formatBytes(run.sizeBytes) : "\u2014"}</td>
            <td class="select-all text-meta text-text-muted">
              {run.destination}/trakkin-{run.id}.tar{run.encrypted ? ".age" : ""}
            </td>
          </tr>
        {/each}
      </Table>
    {:else if !error}<p class="text-meta text-text-muted">
        {loading ? "Loading backups\u2026" : "No backups yet."}
      </p>{/if}
  {:else}
    <p class="text-label text-text-muted">{backupUnavailable(settings.embedded)}</p>
  {/if}
</AdminSection>
