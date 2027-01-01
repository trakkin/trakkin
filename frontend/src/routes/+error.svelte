<script lang="ts">
import { resolve } from "$app/paths";
import { page } from "$app/state";
import ArrowLeft from "@lucide/svelte/icons/arrow-left";
import CircleAlert from "@lucide/svelte/icons/circle-alert";
import FileQuestion from "@lucide/svelte/icons/file-question";
import { Button, EmptyState } from "@trakkin/svelte";
</script>

<svelte:head>
  <title>Trakkin &middot; {page.status}</title>
</svelte:head>
<EmptyState
  class="h-full overflow-y-auto"
  icon={page.status === 404 ? FileQuestion : CircleAlert}
  title={page.status === 404 ? "Page not found" : "Couldn't open this page"}
  description={page.status === 404 ? "Check the address or use Quick jump to find a page." : page.error?.message}
>
  {#snippet actions()}
    <Button
      href={resolve("activity")}
      size="sm"
    >
      <ArrowLeft size={14} />Back to activity
    </Button>
  {/snippet}
</EmptyState>
