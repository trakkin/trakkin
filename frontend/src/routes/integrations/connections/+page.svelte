<script lang="ts">
import ConnectionsWorkspace from "$/routes/integrations/connections/ConnectionsWorkspace.svelte";
import { PageFrame } from "@trakkin/svelte";

let workspace = $state<{ refresh: () => Promise<void> }>();
let refreshing = $state(true);
</script>

<PageFrame
  title="Connections"
  refresh={{
    label: "Refresh connections",
    busy: refreshing,
    disabled: !workspace,
    onclick: () => workspace?.refresh(),
  }}
>
  <ConnectionsWorkspace
    bind:this={workspace}
    onLoadingChange={(loading) => (refreshing = loading)}
  />
</PageFrame>
