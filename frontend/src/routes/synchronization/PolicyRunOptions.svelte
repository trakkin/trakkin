<script lang="ts">
import { CheckboxField, Panel } from "@trakkin/svelte";

type Props = {
  enabled: boolean;
  review: boolean;
  unchecked: string[];
};

let { enabled = $bindable(), review = $bindable(), unchecked }: Props = $props();
</script>

<Panel
  class="min-w-0 divide-y divide-border-subtle"
  role="group"
  aria-label="Run options"
>
  <CheckboxField
    class="px-4 py-3.5"
    label="Enable automatic runs"
    description="Run after saving and when a source or mapping changes."
    bind:checked={enabled}
  >
    {#if enabled && unchecked.length}
      <span class="mt-1 block text-meta text-text-secondary">
        Automatic scanning and the timer are off for {unchecked.join(", ")}. Use a webhook or scan manually to pick up
        changes.
      </span>
    {/if}
  </CheckboxField>
  <CheckboxField
    class="px-4 py-3.5"
    label="Review changes before applying"
    description={review
      ? "Wait for your approval before writing to a destination."
      : "Changes apply on their own. Removals, replaced notes and restarted titles still wait for you."}
    bind:checked={review}
  />
</Panel>
