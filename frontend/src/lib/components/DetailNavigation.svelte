<script lang="ts">
import ChevronLeft from "@lucide/svelte/icons/chevron-left";
import ChevronRight from "@lucide/svelte/icons/chevron-right";
import { IconButton, isShortcut } from "@trakkin/svelte";

type Props = {
  label: string;
  position: number;
  total: number;
  disabled?: boolean;
  onselect: (index: number) => void;
};

let { label, position, total, disabled = false, onselect }: Props = $props();

let controls = $state<HTMLDivElement>();

function move(offset: number) {
  const next = position + offset;
  if (!disabled && position >= 0 && next >= 0 && next < total) onselect(next);
}

function navigate(event: KeyboardEvent) {
  if (!controls || disabled || event.shiftKey || !isShortcut(event)) return;
  if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return;
  if (event.target instanceof Element) {
    if (event.target.closest('[role="tablist"], [role="radiogroup"], [role="slider"], [role="listbox"]')) return;
    const dialog = event.target.closest('[role="dialog"], [role="alertdialog"]');
    if (dialog && !dialog.contains(controls)) return;
  }
  event.preventDefault();
  move(event.key === "ArrowLeft" ? -1 : 1);
}
</script>

<svelte:window onkeydown={navigate} />

{#if total > 1 && position >= 0}
  <div
    bind:this={controls}
    class="control-group border-r border-border-subtle pr-1.5 text-meta text-text-muted"
  >
    <IconButton
      label={`Previous ${label}`}
      title={`Previous ${label} (\u2190)`}
      size="sm"
      variant="ghost"
      icon={ChevronLeft}
      aria-disabled={disabled || position <= 0}
      aria-keyshortcuts="ArrowLeft"
      class="aria-disabled:cursor-default aria-disabled:opacity-45"
      onclick={() => move(-1)}
    />
    <span
      class="whitespace-nowrap tabular-nums"
      aria-live="polite"
    >
      {position + 1} / {total}
    </span>
    <IconButton
      label={`Next ${label}`}
      title={`Next ${label} (\u2192)`}
      size="sm"
      variant="ghost"
      icon={ChevronRight}
      aria-disabled={disabled || position + 1 >= total}
      aria-keyshortcuts="ArrowRight"
      class="aria-disabled:cursor-default aria-disabled:opacity-45"
      onclick={() => move(1)}
    />
  </div>
{/if}
