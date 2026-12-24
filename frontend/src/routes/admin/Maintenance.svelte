<script lang="ts">
import { resolve } from "$app/paths";
import Archive from "@lucide/svelte/icons/archive";
import Box from "@lucide/svelte/icons/box";
import TriangleAlert from "@lucide/svelte/icons/triangle-alert";
import Wrench from "@lucide/svelte/icons/wrench";
import { Button } from "@trakkin/svelte";
import { latestRelease, type Overview } from "#/lib/api/generated/client.ts";
import { formatTimestamp } from "#/lib/presentation/format.ts";
import AdminSection from "#/routes/admin/AdminSection.svelte";
import { backupUnavailable } from "#/routes/admin/backups.ts";

type Props = {
  overview: Overview;
  busy: boolean;
  onrefresh: () => Promise<void>;
};

let { overview, busy, onrefresh }: Props = $props();
let checking = $state(false);
let failed = $derived(overview.releaseCheckFailed);
const release = $derived(overview.latestRelease);

function date(value?: number | null, fallback = "Never") {
  return value ? formatTimestamp(value * 1000) : fallback;
}

async function check() {
  checking = true;
  const result = await latestRelease().catch(() => null);
  await onrefresh();
  if (!result) failed = true;
  checking = false;
}
</script>

<AdminSection
  title="Maintenance"
  icon={Wrench}
>
  <div class="divide-y divide-border-subtle">
    <div class="flex flex-wrap items-center gap-3 pb-4">
      <Box
        size={17}
        class="text-text-muted"
        aria-hidden="true"
      />
      <div class="min-w-28 flex-1 space-y-1">
        <h3 class="text-label font-medium">Trakkin updates</h3>
        <p class="text-meta text-text-muted">
          {#if release?.updateAvailable}Version {release.version} is available.
          {:else if release && !failed}Trakkin is up to date.{/if}
          Last check &middot; {date(overview.releaseCheckedAt)}
        </p>
      </div>
      {#if release?.updateAvailable}<Button
          size="sm"
          href="https://github.com/trakkin/trakkin/releases/latest"
        >
          View release
        </Button>{/if}
      <Button
        size="sm"
        icon={failed ? TriangleAlert : undefined}
        variant={failed ? "warning" : "secondary"}
        title={failed ? "Could not check GitHub for updates. Try again." : undefined}
        aria-live="polite"
        loading={checking}
        disabled={busy}
        onclick={check}
      >
        {failed ? "Check failed \u00b7 Retry" : "Check for updates"}
      </Button>
    </div>
    <div class="grid grid-cols-[auto_1fr_auto] items-center gap-x-3 gap-y-1 pt-4">
      <Archive
        size={17}
        class="text-text-muted @xl:row-span-2"
        aria-hidden="true"
      />
      <h3 class="text-label font-medium">Backups</h3>
      {#if overview.backupsAvailable}<Button
          class="@xl:row-span-2"
          size="sm"
          href={resolve("admin/configuration") + "#backups"}
        >
          Manage backups
        </Button>{/if}
      <div
        class="col-span-full row-start-2 flex flex-wrap items-center gap-x-1.5 gap-y-1 text-meta text-text-muted @max-sm:tracking-tight @sm:gap-x-3 @xl:col-span-1 @xl:col-start-2"
      >
        {#if overview.backupsAvailable}
          <span>
            Last successful backup &middot; <span class="text-text-secondary">{date(overview.lastBackup)}</span>
          </span>
          <span class="border-l border-border-strong pl-1.5 @sm:pl-3">
            Next run &middot; <span class="text-text-secondary">{date(overview.nextBackup, "Not scheduled")}</span>
          </span>
        {:else}{backupUnavailable(overview.embedded)}{/if}
      </div>
    </div>
  </div>
</AdminSection>
