<script lang="ts">
import { resolve } from "$app/paths";
import { page } from "$app/state";
import { ArrowLeft, CircleAlert, FileQuestion } from "@lucide/svelte";
import { Button, EmptyState } from "@trakkin/svelte";
</script>

<svelte:head><title>Trakkin &middot; {page.status}</title></svelte:head>
<EmptyState
  class="h-full overflow-y-auto"
  icon={page.status === 404 ? FileQuestion : CircleAlert}
  title={page.status === 404 ? "Page not found" : "Could not open this page"}
  description={page.status === 404 ? "Check the address or use Quick jump to find a page." : page.error?.message}
>
  {#snippet actions()}<Button
      href={resolve("activity")}
      size="sm"
    >
      <ArrowLeft size={14} />Back to activity
    </Button>{/snippet}
</EmptyState>
