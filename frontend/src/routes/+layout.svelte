<script lang="ts">
import "$/app.css";
import AppShell from "$/lib/components/AppShell.svelte";
import type { LayoutProps as Props } from "$/routes/$types";

let { children }: Props = $props();
</script>

<AppShell>{@render children()}</AppShell>
