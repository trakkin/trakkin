<script lang="ts">
import { resolve } from "$app/paths";
import { page } from "$app/state";
import { Tabs } from "@trakkin/svelte";

const items = [
  { label: "Records", href: resolve("/mappings") },
  { label: "Sources", href: resolve("/mappings/sources") },
];
</script>

<Tabs.Navigation
  label="Mapping views"
  {items}
  current={page.url.pathname}
/>
