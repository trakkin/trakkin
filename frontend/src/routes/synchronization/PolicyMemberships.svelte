<script lang="ts">
import ArrowRight from "@lucide/svelte/icons/arrow-right";
import ListPlus from "@lucide/svelte/icons/list-plus";
import X from "@lucide/svelte/icons/x";
import { Button, CheckboxField, IconButton, Notice, Panel, SectionHeading, Select } from "@trakkin/svelte";
import type { MembershipRoute } from "#/lib/api/generated/client.ts";
import type { LibraryDirectory } from "#/lib/api/library-directory.ts";
import { libraryName } from "#/lib/presentation/connections.ts";
import { listOptions, type ProfileResults } from "#/lib/presentation/policy.ts";

type Props = {
  directory: LibraryDirectory;
  profiles: ProfileResults;
  sources: string[];
  destinations: string[];
  review: boolean;
  routes: MembershipRoute[];
  onroutes: (routes: MembershipRoute[]) => void;
};

let { directory, profiles, sources, destinations, review, routes, onroutes }: Props = $props();

let from = $state("");
let to = $state("");
const names = $derived(new Map(Array.from(directory.byId, ([id, entry]) => [id, libraryName(entry)])));
const inputs = $derived(listOptions(sources, profiles, names, "read"));
const outputs = $derived(listOptions(destinations, profiles, names, "write"));
const available = $derived(
  outputs.filter(
    (item) => !routes.some((route) => route.destination === item.id && route.destinationList === item.key),
  ),
);
const input = $derived(inputs.find((item) => item.value === from));
const output = $derived(available.find((item) => item.value === to));

function connect() {
  if (!input || !output) return;
  onroutes([
    ...routes,
    { source: input.id, sourceList: input.key, destination: output.id, destinationList: output.key, mirror: false },
  ]);
  from = "";
  to = "";
}
</script>

{#if routes.length || (inputs.length && outputs.length)}
  <Panel
    class="space-y-3 p-3"
    role="group"
    aria-label="List membership"
  >
    <SectionHeading
      level={3}
      icon={ListPlus}
    >
      List membership
    </SectionHeading>
    {#each routes as route, index (JSON.stringify([route.destination, route.destinationList]))}
      {const source = $derived(inputs.find((item) => item.id === route.source && item.key === route.sourceList))}
      {const target = $derived(
        outputs.find((item) => item.id === route.destination && item.key === route.destinationList),
      )}
      <div class="space-y-2 border-t border-border-subtle pt-3">
        <div class="flex items-center gap-2 text-label wrap-anywhere">
          <span>{source?.label ?? route.sourceList}</span><ArrowRight
            class="shrink-0"
            size={14}
            aria-label="to"
          /><span>{target?.label ?? route.destinationList}</span>
          <IconButton
            class="ml-auto"
            size="sm"
            label="Disconnect lists"
            icon={X}
            onclick={() => onroutes(routes.filter((_, i) => i !== index))}
          />
        </div>
        {#if !source || !target}
          {#if typeof profiles[route.source] === "object" && typeof profiles[route.destination] === "object"}
            <Notice tone="warning">Check that both lists are still available.</Notice>
          {/if}
        {:else if target.removable || route.mirror}
          <CheckboxField
            label="Mirror this list"
            description={target.removable
              ? "Review removals when the source confirms an item is off the list."
              : undefined}
            checked={route.mirror ?? false}
            onCheckedChange={(mirror) => onroutes(routes.map((r, i) => (i === index ? { ...r, mirror } : r)))}
          />
          {#if !target.removable}
            <Notice tone="warning">
              Turn off mirroring. This list no longer supports removals for every item type.
            </Notice>
          {/if}
        {:else}
          <p class="text-meta text-text-muted">Additions only</p>
        {/if}
        {#if target?.autoConsumed && !review}
          <Notice tone="warning">
            This list automatically removes items. Enable review to avoid adding them back unintentionally.
          </Notice>
        {/if}
      </div>
    {/each}
    {#if inputs.length && available.length}
      <p class="text-meta text-text-muted">
        Connect lists to copy additions. Items already on the destination list stay there by default.
      </p>
      <div class="grid items-center gap-2 sm:grid-cols-[minmax(0,1fr)_minmax(0,1fr)_auto]">
        <Select
          ariaLabel="Source list"
          placeholder="Source list"
          items={inputs}
          bind:value={from}
        />
        <Select
          ariaLabel="Destination list"
          placeholder="Destination list"
          items={available}
          bind:value={to}
        />
        <Button
          size="sm"
          disabled={!input || !output}
          onclick={connect}
        >
          Connect lists
        </Button>
      </div>
    {/if}
  </Panel>
{/if}
