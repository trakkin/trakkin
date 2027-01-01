<script lang="ts">
import Box from "@lucide/svelte/icons/box";
import TriangleAlert from "@lucide/svelte/icons/triangle-alert";
import Wrench from "@lucide/svelte/icons/wrench";
import { Button } from "@trakkin/svelte";
import { formatTimestamp } from "@trakkin/svelte/format";
import { latestRelease, type Overview } from "#/lib/api/generated/client.ts";
import AdminSection from "#/routes/admin/AdminSection.svelte";

type Props = {
  overview: Overview;
  loading: boolean;
  onrefresh: () => Promise<void>;
};

let { overview, loading, onrefresh }: Props = $props();

let checking = $state(false);
let failed = $derived(overview.releaseCheckFailed);
const release = $derived(overview.latestRelease);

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
  <div class="flex flex-wrap items-center gap-3">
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
        Last check &middot; {overview.releaseCheckedAt ? formatTimestamp(overview.releaseCheckedAt * 1000) : "Never"}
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
      title={failed ? "Couldn't check GitHub for updates. Try again." : undefined}
      aria-live="polite"
      loading={checking}
      disabled={loading}
      onclick={check}
    >
      {failed ? "Check failed \u00b7 Retry" : "Check for updates"}
    </Button>
  </div>
</AdminSection>
