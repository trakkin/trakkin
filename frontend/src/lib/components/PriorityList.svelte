<script
  lang="ts"
  generics="T extends { id: string }"
>
import { tick, type Snippet } from "svelte";
import { dragHandleZone, SOURCES, TRIGGERS, type DndEvent } from "svelte-dnd-action";
import { fromAction } from "svelte/attachments";

type Props = {
  label: string;
  class?: string;
  items: T[];
  disabled: boolean;
  dragging: boolean;
  onstart?: () => void;
  onreorder: (order: T[]) => void | Promise<void>;
  children: Snippet<[T, number, string]>;
};

let {
  label,
  class: className,
  items,
  disabled,
  dragging = $bindable(),
  onstart,
  onreorder,
  children,
}: Props = $props();

const zone = $props.id();
const handleId = (id: string) => `priority-${zone}-${id}`;
let staged = $state.raw<T[]>();
let original: string[] = [];
let cancelled = false;

function consider({ detail }: CustomEvent<DndEvent<T>>) {
  const { info } = detail;
  if (info.trigger === TRIGGERS.DRAG_STARTED) {
    original = items.map((item) => item.id);
    cancelled = false;
    dragging = true;
    onstart?.();
  }
  staged = detail.items;
  // Keyboard moves finalize on every arrow press. Only save when the user drops the row.
  if (info.trigger === TRIGGERS.DRAG_STOPPED) void finish(detail);
}

function finalize({ detail }: CustomEvent<DndEvent<T>>) {
  staged = detail.items;
  if (detail.info.source === SOURCES.POINTER) void finish(detail);
}

async function finish({ items: order, info }: DndEvent<T>) {
  staged = undefined;
  if (!dragging) return;
  dragging = false;
  const ids = new Set(order.map((item) => item.id));
  const valid =
    order.length === items.length &&
    ids.size === order.length &&
    items.length === original.length &&
    items.every(({ id }, index) => id === original[index] && ids.has(id));
  const changed = order.some(({ id }, index) => id !== original[index]);
  if (!cancelled && info.trigger !== TRIGGERS.DROPPED_OUTSIDE_OF_ANY && valid && changed) {
    await onreorder(order);
  }
  await tick();
  document.getElementById(handleId(info.id))?.focus({ preventScroll: true });
}
</script>

<ul
  aria-label={label}
  class={className}
  {@attach fromAction(dragHandleZone, () => ({
    items: staged ?? items,
    type: zone,
    dragDisabled: disabled,
    dropFromOthersDisabled: true,
    dropTargetStyle: {},
    flipDurationMs: 0,
    dropAnimationDisabled: true,
    delayTouchStart: true,
  }))}
  onconsider={consider}
  onfinalize={finalize}
  onkeydowncapture={(event) => {
    if (dragging && event.key === "Escape") cancelled = true;
  }}
>
  {#each staged ?? items as item, index (item.id)}
    {@render children(item, index, handleId(item.id))}
  {/each}
</ul>
