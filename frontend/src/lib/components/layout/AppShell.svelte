<script lang="ts">
import AccountControls from "$/lib/components/layout/AccountControls.svelte";
import { accessIssue, navigation as pages } from "$/lib/components/layout/navigation";
import NotificationCenter from "$/lib/components/layout/NotificationCenter.svelte";
import { noteActivity, session } from "$/lib/state/session";
import { goto } from "$app/navigation";
import { page } from "$app/state";
import icon from "@trakkin/brand/main/icon.svg";
import { WorkspaceShell } from "@trakkin/svelte";
import type { Snippet } from "svelte";

type Props = {
  children: Snippet;
};

let { children }: Props = $props();

const year = new Date().getFullYear();
const navigation = $derived(pages.filter(({ href }) => !accessIssue(href, $session)));
const denied = $derived(accessIssue(page.url.pathname, $session));
const current = $derived(
  navigation.find(({ href }) => page.url.pathname === href || page.url.pathname.startsWith(href + "/"))?.href,
);
</script>

<svelte:window
  onpointerdown={noteActivity}
  onwheel={noteActivity}
  onkeydown={noteActivity}
/>

<WorkspaceShell
  brand={{ icon, name: "Trakkin" }}
  formatTitle={(title) => `Trakkin \u00b7 ${title}`}
  {navigation}
  {current}
  onnavigate={(href) => void goto(href)}
>
  {#snippet sidebarActions()}
    <NotificationCenter />
  {/snippet}
  {#snippet sidebarFooter()}
    <a
      class="mb-2 ml-auto block w-fit px-2 text-meta text-text-disabled transition-colors duration-(--motion-fast) hover:text-text-secondary"
      href="https://trakkin.dev"
      title="Made by @eliasbenb">&copy; {year}</a
    >
    {#if !$session?.authenticationDisabled}<div class="border-t border-border-subtle pt-3">
        <AccountControls />
      </div>{/if}
  {/snippet}
  {#snippet mobileActions()}
    <NotificationCenter />
  {/snippet}
  {#snippet mobileFooter()}
    {#if !$session?.authenticationDisabled}
      <AccountControls />
    {/if}
  {/snippet}
  {#if denied}
    <p class="p-6 text-label text-text-muted">{denied}</p>
  {:else}
    {@render children()}
  {/if}
</WorkspaceShell>
