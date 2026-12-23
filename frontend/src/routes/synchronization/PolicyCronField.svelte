<script lang="ts">
import { Button, TextInput } from "@trakkin/svelte";
import { Popover } from "bits-ui";
import type { CronField } from "#/lib/presentation/policy-schedule.ts";

type Props = {
  field: CronField;
  value: string;
  disabled: boolean;
  onapply: (value: string) => void;
};

let { field, value, disabled, onapply }: Props = $props();

const id = $props.id();
const title = $derived(field.title ?? field.label);
let open = $state(false);
let exact = $state<number>();
const inRange = (number: number | undefined): number is number =>
  number !== undefined && Number.isInteger(number) && number >= field.min && number <= field.max;

function apply(value: string) {
  onapply(value);
  open = false;
}
</script>

<Popover.Root
  bind:open
  onOpenChange={(open) => {
    if (!open) return;
    const current = /^\d+$/.test(value) ? Number(value) : undefined;
    exact = inRange(current) ? current : undefined;
  }}
>
  <Popover.Trigger
    {disabled}
    class="rounded-control px-1.5 py-1 text-meta text-text-muted underline decoration-border-strong underline-offset-4 outline-none hover:text-accent focus-visible:ring-2 focus-visible:ring-accent/40 data-[state=open]:text-accent disabled:opacity-50"
  >
    {field.label}
  </Popover.Trigger>
  <Popover.Portal>
    <Popover.Content
      role="dialog"
      sideOffset={6}
      collisionPadding={12}
      aria-labelledby={id}
      class="z-50 max-w-[calc(100vw-1.5rem)] overflow-y-auto rounded-overlay border border-border-strong bg-surface-raised p-3 text-text-primary shadow-xl outline-none max-h-[var(--bits-popover-content-available-height)]"
    >
      <div class="mb-2 flex items-center justify-between gap-3">
        <h3
          {id}
          class="text-label font-semibold"
        >
          {title}
        </h3>
        <Button
          type="button"
          size="sm"
          variant="ghost"
          aria-pressed={value === "*"}
          onclick={() => apply("*")}
        >
          Any (*)
        </Button>
      </div>
      {#if field.choices}
        <div class="grid grid-cols-3 gap-1">
          {#each field.choices as label, index (label)}
            {const option = $derived(String(index + field.min))}
            <Button
              type="button"
              size="sm"
              variant={value === option ? "primary" : "ghost"}
              aria-pressed={value === option}
              onclick={() => apply(option)}
            >
              {label}
            </Button>
          {/each}
        </div>
      {:else}
        <form
          class="flex items-center gap-2"
          onsubmit={(event) => {
            event.preventDefault();
            if (inRange(exact)) apply(String(exact));
          }}
        >
          <TextInput
            type="number"
            min={field.min}
            max={field.max}
            step={1}
            value={exact}
            oninput={(event) => (exact = event.currentTarget.valueAsNumber)}
            class="w-23 font-mono"
            controlSize="sm"
            aria-label={title}
            placeholder={`${field.min}-${field.max}`}
            required
          />
          <Button
            type="submit"
            size="sm"
            variant="primary"
            disabled={!inRange(exact)}
          >
            Set
          </Button>
        </form>
      {/if}
    </Popover.Content>
  </Popover.Portal>
</Popover.Root>
