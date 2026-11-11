<script lang="ts">
import { Button } from "@trakkin/svelte";

type Props = {
  busy: boolean;
  saving: boolean;
  oncancel: () => void;
};

let { busy, saving, oncancel }: Props = $props();
</script>

<div class="flex items-center justify-end gap-2">
  <Button
    size="sm"
    disabled={busy}
    onclick={oncancel}>Cancel</Button
  >
  <Button
    type="submit"
    size="sm"
    variant="primary"
    disabled={busy}
    loading={saving}>Save changes</Button
  >
</div>
