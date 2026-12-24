<script lang="ts">
import CircleHelp from "@lucide/svelte/icons/circle-help";
import { CopyButton, IconButton } from "@trakkin/svelte";
import { Popover } from "bits-ui";
import type { Snippet } from "svelte";

type Props = {
  label: string;
  variable?: string;
  managed?: boolean;
  disabledReason?: string;
  warning?: string;
  description?: string;
  children: Snippet;
};

let { label, variable, managed = false, disabledReason, warning, description, children }: Props = $props();
const hint = $derived(managed ? "Set by environment" : disabledReason);
</script>

<div class="row-span-2 grid min-w-0 grid-rows-subgrid gap-y-1.5 text-label">
  <div class="flex min-h-7 flex-wrap items-center gap-x-2">
    <div class="flex min-w-0 items-center gap-0.5">
      <span class="font-medium text-text-primary">{label}</span>
      {#if description}
        <Popover.Root>
          <Popover.Trigger>
            {#snippet child({ props })}
              <IconButton
                {...props}
                icon={CircleHelp}
                size="xs"
                variant="ghost"
                label={`About ${label}`}
              />
            {/snippet}
          </Popover.Trigger>
          <Popover.Portal>
            <Popover.Content
              role="dialog"
              aria-label={`About ${label}`}
              align="start"
              sideOffset={6}
              collisionPadding={12}
              class="z-50 w-[min(20rem,calc(100vw-1.5rem))] rounded-panel border border-border-strong bg-surface-overlay p-3 text-label leading-relaxed text-text-secondary shadow-lg outline-none"
            >
              {description}
            </Popover.Content>
          </Popover.Portal>
        </Popover.Root>
      {/if}
      {#if hint}<span class="ml-1 text-meta text-text-muted">{hint}</span>{/if}
      {#if warning}<span class="ml-1 text-meta text-warning">{warning}</span>{/if}
    </div>
    {#if variable}
      <div class="flex min-w-[min(9rem,100%)] flex-1 items-center justify-end gap-0.5 text-text-muted">
        <code class="min-w-0 select-all text-right font-mono text-[0.6875rem] wrap-anywhere">
          {#each variable.split("_") as part, index}{#if index}_<wbr />{/if}{part}{/each}
        </code>
        <CopyButton
          iconOnly
          label={`Copy ${variable}`}
          value={variable}
        />
      </div>
    {/if}
  </div>
  <div class="min-w-0">{@render children()}</div>
</div>
