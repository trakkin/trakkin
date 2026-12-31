<script lang="ts">
import { Checkbox, Panel } from "@trakkin/svelte";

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
  <label class="flex items-start gap-2.5 px-4 py-3.5">
    <Checkbox
      class="mt-0.5"
      bind:checked={enabled}
      aria-label="Enable automatic runs"
    />
    <span>
      <span class="block text-label font-medium">Enable automatic runs</span>
      <span class="block text-meta text-text-muted"> Run after saving and when a source or mapping changes. </span>
      {#if enabled && unchecked.length}
        <span class="mt-1 block text-meta text-text-secondary">
          Trakkin only looks for changes in {unchecked.join(", ")} when you ask. You can change that in the connection's settings.
        </span>
      {/if}
    </span>
  </label>
  <label class="flex items-start gap-2.5 px-4 py-3.5">
    <Checkbox
      class="mt-0.5"
      aria-label="Review changes before applying"
      bind:checked={review}
    />
    <span>
      <span class="block text-label font-medium">Review changes before applying</span>
      <span class="block text-meta text-text-muted">
        {review
          ? "Wait for your approval before writing to a destination."
          : "Changes apply on their own. Removals, replaced notes and restarted titles still wait for you."}
      </span>
    </span>
  </label>
</Panel>
