<script lang="ts">
import { Chip } from "@trakkin/svelte";

type Props = { rejected: boolean; class?: string };

let { rejected, class: className }: Props = $props();
</script>

<Chip
  size="inline"
  class={className}
  tone={rejected ? "neutral" : "success"}
  status
>
  {rejected ? "Excluded" : "Valid"}
</Chip>
