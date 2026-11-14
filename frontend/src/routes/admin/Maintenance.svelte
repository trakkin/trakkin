<script lang="ts">
import type { Overview } from "$/lib/api/generated/client";
import { formatTimestamp } from "$/lib/presentation/format";
import AdminSection from "$/routes/admin/AdminSection.svelte";
import { backupUnavailable } from "$/routes/admin/backups";
import { resolve } from "$app/paths";
import { Archive, Wrench } from "@lucide/svelte";
import { Button } from "@trakkin/svelte";

let { overview }: { overview: Overview } = $props();

function date(value?: number | null, fallback = "Never") {
  return value ? formatTimestamp(value * 1000) : fallback;
}
</script>

<AdminSection
  title="Maintenance"
  icon={Wrench}
>
  <div class="grid grid-cols-[auto_1fr_auto] items-center gap-x-3 gap-y-1">
    <Archive
      size={17}
      class="text-text-muted @xl:row-span-2"
      aria-hidden="true"
    />
    <h3 class="text-label font-medium">Backups</h3>
    {#if overview.backupsAvailable}<Button
        class="@xl:row-span-2"
        size="sm"
        href={resolve("/admin/configuration") + "#backups"}>Manage backups</Button
      >{/if}
    <div
      class="col-span-full row-start-2 flex flex-wrap items-center gap-x-1.5 gap-y-1 text-meta text-text-muted @max-sm:tracking-tight @sm:gap-x-3 @xl:col-span-1 @xl:col-start-2"
    >
      {#if overview.backupsAvailable}
        <span>Last successful backup &middot; <span class="text-text-secondary">{date(overview.lastBackup)}</span></span
        >
        <span class="border-l border-border-strong pl-1.5 @sm:pl-3"
          >Next run &middot; <span class="text-text-secondary">{date(overview.nextBackup, "Not scheduled")}</span></span
        >
      {:else}{backupUnavailable(overview.embedded)}{/if}
    </div>
  </div>
</AdminSection>
