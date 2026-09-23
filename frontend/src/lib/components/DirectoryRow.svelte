<script lang="ts">
import { ChevronDown, type IconProps } from "@lucide/svelte";
import { Chip, IconButton, type ChipTone } from "@trakkin/svelte";
import type { Component, Snippet } from "svelte";

type Props = {
  name: string;
  icon: Component<Omit<IconProps, "icon" | "iconNode">>;
  metadata: Snippet;
  status: { label: string; tone: ChipTone };
  actions: Snippet;
  disclosure: { expanded: boolean; controls: string; toggle: () => void };
  children?: Snippet;
};

let { name, icon: Icon, metadata, status, actions, disclosure, children }: Props = $props();

const toggleLabel = $derived(`${disclosure.expanded ? "Collapse" : "Expand"} ${name}`);
</script>

<li
  aria-label={name}
  class="min-w-0"
>
  <div class="interactive-row">
    <div class="page-gutter @container relative min-w-0 py-3">
      <div class="flex flex-wrap items-center gap-x-3 gap-y-2">
        <div class="flex min-w-0 basis-full items-center gap-2.5 @xl:flex-1">
          <span
            aria-hidden="true"
            class="grid size-9 shrink-0 place-items-center rounded-control border border-border-subtle bg-surface-raised text-text-secondary"
          >
            <Icon
              size={17}
              strokeWidth={1.7}
            />
          </span>
          <div class="min-w-0 flex-1">
            <div class="control-group min-w-0 text-label">
              <h3
                class="min-w-0 line-clamp-2 font-semibold wrap-anywhere text-text-primary"
                title={name}
              >
                <button
                  type="button"
                  aria-controls={disclosure.controls}
                  aria-expanded={disclosure.expanded}
                  title={toggleLabel}
                  class="max-w-full cursor-pointer text-left outline-none after:absolute after:inset-0 after:rounded-control focus-visible:after:ring-2 focus-visible:after:ring-inset focus-visible:after:ring-accent"
                  onclick={disclosure.toggle}>{name}</button
                >
              </h3>
              <Chip
                size="inline"
                tone={status.tone}
                status
                aria-live="polite">{status.label}</Chip
              >
            </div>
            <div class="mt-0.5 flex min-w-0 items-center gap-1.5 text-meta text-text-muted">{@render metadata()}</div>
          </div>
        </div>
        <div class="control-group relative ml-auto min-w-0 max-w-full flex-wrap justify-end">
          {@render actions()}
          <IconButton
            aria-controls={disclosure.controls}
            aria-expanded={disclosure.expanded}
            label={toggleLabel}
            size="sm"
            onclick={disclosure.toggle}
          >
            <ChevronDown
              aria-hidden="true"
              class={["transition-transform", disclosure.expanded && "rotate-180"]}
            />
          </IconButton>
        </div>
      </div>
    </div>
  </div>
  {@render children?.()}
</li>
