<script lang="ts">
import Save from "@lucide/svelte/icons/save";
import { Button } from "@trakkin/svelte";
import { sentenceLabel } from "@trakkin/svelte/format";

type Props = {
  /** What is saved, such as "checks". */
  label: string;
  dirty: boolean;
  saved: boolean;
  busy: boolean;
  disabled?: boolean;
  oncancel: () => void;
  /** Left out if the button submits the form around it. */
  onsave?: () => void;
};

let { label, dirty, saved, busy, disabled = false, oncancel, onsave }: Props = $props();
</script>

{#if dirty}
  <div class="control-group">
    <Button
      size="sm"
      variant="ghost"
      disabled={busy}
      onclick={oncancel}
    >
      Cancel
    </Button>
    <Button
      type={onsave ? "button" : "submit"}
      size="sm"
      variant="ghost"
      icon={Save}
      loading={busy}
      {disabled}
      onclick={onsave}
    >
      Save {label}
    </Button>
  </div>
{:else if saved}
  <span
    role="status"
    class="text-meta text-success"
  >
    {sentenceLabel(label)} saved
  </span>
{/if}
