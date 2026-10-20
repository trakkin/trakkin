<script lang="ts">
import "@fontsource-variable/geist/index.css";
import "@fontsource-variable/geist-mono/index.css";
import "$/app.css";
import SessionGate from "$/lib/components/auth/SessionGate.svelte";
import AppShell from "$/lib/components/layout/AppShell.svelte";
import type { LayoutProps as Props } from "$/routes/$types";
import favicon from "@trakkin/brand/main/icon.svg";

let { children }: Props = $props();
</script>

<svelte:head>
  <link
    href={favicon}
    rel="icon"
    type="image/svg+xml"
  />
</svelte:head>
<SessionGate>
  <AppShell>{@render children()}</AppShell>
</SessionGate>
