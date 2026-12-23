<script lang="ts">
import { Button } from "@trakkin/svelte";
import type { Snippet } from "svelte";

type Props = {
  busy: boolean;
  saving: boolean;
  oncancel: () => void;
  label?: string;
  children?: Snippet;
};

let { busy, saving, oncancel, label = "Save changes", children }: Props = $props();
</script>

<div class="flex flex-wrap items-center justify-end gap-2">
  {@render children?.()}
  <Button
    size="sm"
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
