<script lang="ts">
import type { IconProps } from "@lucide/svelte";
import ChevronDown from "@lucide/svelte/icons/chevron-down";
import { Chip, IconButton, MediaArtwork, Spinner, type ArtworkImage, type ChipTone } from "@trakkin/svelte";
import type { Component, Snippet } from "svelte";

type Props = {
  name: string;
  title?: string;
  href?: string;
  icon: Component<Omit<IconProps, "icon" | "iconNode">>;
  images?: ArtworkImage[];
  inline?: boolean;
  leading?: Snippet;
  metadata: Snippet;
  status: { label: string; tone: ChipTone; pending?: boolean };
  actions: Snippet;
  details?: Snippet;
  detailsLabel?: string;
  detailsDisabled?: boolean;
  disclosure?: { expanded: boolean; controls: string; toggle: () => void };
  children?: Snippet;
};

let {
  name,
  title = name,
  href,
  icon: Icon,
  images,
  inline = false,
  leading,
  metadata,
  status,
  actions,
  details,
  detailsLabel,
  detailsDisabled = false,
  disclosure,
  children,
}: Props = $props();

const detailsId = $props.id();
let showingDetails = $state(false);
const expanded = $derived(disclosure?.expanded ?? showingDetails);
const controls = $derived(disclosure?.controls ?? detailsId);
const toggleLabel = $derived(
  disclosure ? `${expanded ? "Collapse" : "Expand"} ${name}` : (detailsLabel ?? `Details for ${name}`),
);

function toggle() {
  if (disclosure) disclosure.toggle();
  else showingDetails = !showingDetails;
}
</script>

<li
  aria-label={name}
  class="min-w-0 focus-visible:bg-accent/5 focus-visible:outline-offset-[-2px]"
>
  <div class="interactive-row">
    <div class="page-gutter @container relative min-w-0 py-3">
      <div class="flex flex-wrap items-center gap-x-3 gap-y-2">
        <div class={["flex min-w-0 items-center gap-2.5", inline ? "flex-1" : "basis-full @xl:flex-1"]}>
          {@render leading?.()}
          <MediaArtwork
            shape="square"
            class="size-9 shrink-0"
            {images}
          >
            {#snippet placeholder()}
              <Icon
                aria-hidden="true"
                class="text-text-secondary"
                size={17}
                strokeWidth={1.7}
              />
            {/snippet}
          </MediaArtwork>
          <div class="min-w-0 flex-1">
            <div class="control-group min-w-0 text-label">
              <h3
                class="min-w-0 line-clamp-2 font-semibold wrap-anywhere text-text-primary"
                {title}
              >
                {#if href}
                  <a
                    {href}
                    class="hover:text-accent hover:underline"
                  >
                    {name}
                  </a>
                {:else if details || disclosure}
                  <button
                    type="button"
                    aria-controls={controls}
                    aria-expanded={expanded}
                    title={toggleLabel}
                    disabled={detailsDisabled}
                    class="max-w-full cursor-pointer text-left outline-none after:absolute after:inset-0 after:rounded-control focus-visible:after:ring-2 focus-visible:after:ring-inset focus-visible:after:ring-accent disabled:cursor-wait"
                    onclick={toggle}
                  >
                    {name}
                  </button>
                {:else}{name}{/if}
              </h3>
              <Chip
                size="inline"
                tone={status.tone}
                status={!status.pending}
                aria-label={status.label}
                aria-live="polite"
                title={status.label}
              >
                {#if status.pending}<Spinner size={12} />{/if}{status.label}
              </Chip>
            </div>
            <div class="mt-0.5 flex min-w-0 items-center gap-1.5 text-meta text-text-muted">{@render metadata()}</div>
          </div>
        </div>
        <div class="control-group relative ml-auto min-w-0 max-w-full flex-wrap justify-end">
          {@render actions()}
          {#if details || disclosure}
            <IconButton
              aria-controls={controls}
              aria-expanded={expanded}
              label={disclosure || detailsLabel ? toggleLabel : "Details"}
              title={toggleLabel}
              size="sm"
              disabled={detailsDisabled}
              onclick={toggle}
            >
              <ChevronDown
                aria-hidden="true"
                class={["transition-transform", expanded && "rotate-180"]}
              />
            </IconButton>
          {/if}
        </div>
      </div>
    </div>
    {#if details}
      <div
        hidden={!expanded}
        id={detailsId}
        class="page-gutter @container pb-3"
      >
        {#if expanded}
          <div class="space-y-3 rounded-panel border border-border-subtle bg-surface-panel p-3">
            {@render details()}
          </div>
        {/if}
      </div>
    {/if}
  </div>
  {@render children?.()}
</li>
