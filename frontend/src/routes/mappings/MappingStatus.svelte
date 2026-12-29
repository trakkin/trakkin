<script lang="ts">
type Props = { rejected: boolean; class?: string };

let { rejected, class: className }: Props = $props();
</script>

<span class={["text-meta", rejected ? "font-medium text-text-secondary" : "text-text-muted", className]}>
  {rejected ? "Excluded" : "Valid"}
</span>
