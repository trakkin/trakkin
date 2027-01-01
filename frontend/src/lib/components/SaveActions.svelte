<script lang="ts">
import { Button } from "@trakkin/svelte";
import type { Snippet } from "svelte";

type Props = {
  /** True while this or another form on the page is saved. */
  busy: boolean;
  saving?: boolean;
  label?: string;
  oncancel: () => void;
  children?: Snippet;
};

let { busy, saving = busy, label = "Save changes", oncancel, children }: Props = $props();
</script>

<div class="flex flex-wrap items-center justify-end gap-2">
  {@render children?.()}
  <Button
    size="sm"
    variant="ghost"
    disabled={busy}
    onclick={oncancel}
  >
    Cancel
  </Button>
  <Button
    type="submit"
    size="sm"
    variant="primary"
    disabled={busy}
    loading={saving}
  >
    {label}
  </Button>
</div>
