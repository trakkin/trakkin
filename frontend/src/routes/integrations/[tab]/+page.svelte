<script lang="ts">
import { currentUser } from "$/lib/state/session";
import type { PageProps as Props } from "$/routes/integrations/[tab]/$types";
import ConnectionsWorkspace from "$/routes/integrations/connections/ConnectionsWorkspace.svelte";
import ProviderWorkspace from "$/routes/integrations/providers/ProviderWorkspace.svelte";
import { goto } from "$app/navigation";
import { resolve } from "$app/paths";
import { PageFrame, Tabs } from "@trakkin/svelte";

let { data }: Props = $props();
let workspace = $state<{ refresh: () => Promise<void> }>();
let refreshing = $state(true);

function selectTab(tab: string) {
  if (tab !== data.tab) void goto(resolve("/integrations/[tab]", { tab }), { keepFocus: true });
}
</script>

<PageFrame
  title="Integrations"
  refresh={{
    label: "Refresh integrations",
    busy: refreshing,
    disabled: !workspace,
    onclick: () => workspace?.refresh(),
  }}
>
  <Tabs.Root
    value={data.tab}
    onValueChange={selectTab}
    class="flex min-h-0 flex-1 flex-col"
  >
    <div class="page-gutter shrink-0 border-b border-border-subtle">
      <Tabs.List aria-label="Integration views">
        <Tabs.Trigger value="connections">Connections</Tabs.Trigger>
        {#if $currentUser?.admin}
          <Tabs.Trigger value="providers">Providers</Tabs.Trigger>
          <Tabs.Trigger value="sources">Sources</Tabs.Trigger>
        {/if}
      </Tabs.List>
    </div>
    <Tabs.Content
      value={data.tab}
      flush
      class="flex min-h-0 flex-1 flex-col"
    >
      {#if data.tab === "connections"}
        <ConnectionsWorkspace
          bind:this={workspace}
          onLoadingChange={(loading) => (refreshing = loading)}
        />
      {:else}
        <ProviderWorkspace
          bind:this={workspace}
          onLoadingChange={(loading) => (refreshing = loading)}
          view={data.tab === "sources" ? "sources" : "providers"}
        />
      {/if}
    </Tabs.Content>
  </Tabs.Root>
</PageFrame>
