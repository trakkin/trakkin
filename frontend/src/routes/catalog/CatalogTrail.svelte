<script lang="ts">
import ArrowLeft from "@lucide/svelte/icons/arrow-left";
import ChevronRight from "@lucide/svelte/icons/chevron-right";
import Ellipsis from "@lucide/svelte/icons/ellipsis";
import { DropdownMenu, IconButton } from "@trakkin/svelte";

type Crumb = { label: string; name: string; select: () => void };
type Props = { crumbs: Crumb[]; onback: () => void };

let { crumbs, onback }: Props = $props();
const parents = $derived(crumbs.slice(0, -1));
const current = $derived(crumbs.at(-1));
</script>

<div class="@container min-w-0 flex-1">
  <nav
    aria-label="Catalog hierarchy"
    class="control-group min-w-0"
  >
    <IconButton
      size="sm"
      label="Back one catalog level"
      icon={ArrowLeft}
      onclick={onback}
    />
    {#if parents.length}
      <div class={parents.length <= 3 ? "@lg:hidden" : undefined}>
        <DropdownMenu.Root>
          <DropdownMenu.Trigger>
            {#snippet child({ props })}<IconButton
                {...props}
                size="sm"
                icon={Ellipsis}
                label="Parent locations"
                variant="ghost"
              />{/snippet}
          </DropdownMenu.Trigger>
          <DropdownMenu.Content
            align="start"
            class="max-w-72"
          >
            {#each parents as crumb}
              <DropdownMenu.Item onSelect={crumb.select}>
                <span
                  class="truncate"
                  title={crumb.label}
                >
                  {crumb.label}
                </span>
              </DropdownMenu.Item>
            {/each}
          </DropdownMenu.Content>
        </DropdownMenu.Root>
      </div>
      {#if parents.length <= 3}
        <div class="hidden min-w-0 max-w-3/5 items-center gap-1 @lg:flex">
          {#each parents as crumb, index}
            {#if index}<ChevronRight
                size={12}
                class="shrink-0 text-text-disabled"
                aria-hidden="true"
              />{/if}
            <button
              type="button"
              class="min-w-0 cursor-pointer truncate rounded-control px-1.5 py-1 text-label text-text-muted hover:bg-white/4 hover:text-text-primary"
              title={crumb.label}
              aria-label={crumb.name}
              onclick={crumb.select}
            >
              {crumb.label}
            </button>
          {/each}
        </div>
      {/if}
      <ChevronRight
        size={12}
        class="shrink-0 text-text-disabled"
        aria-hidden="true"
      />
    {/if}
    {#if current}
      <span
        aria-current="page"
        tabindex="-1"
        class="min-w-0 truncate rounded-control text-label font-semibold text-text-primary"
        title={current.label}
      >
        {current.label}
      </span>
    {/if}
  </nav>
</div>
