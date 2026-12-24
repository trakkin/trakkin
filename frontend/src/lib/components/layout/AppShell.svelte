<script lang="ts">
import { goto } from "$app/navigation";
import { page } from "$app/state";
import Search from "@lucide/svelte/icons/search";
import icon from "@trakkin/brand/main/icon.svg";
import { IconButton, WorkspaceShell } from "@trakkin/svelte";
import type { Snippet } from "svelte";
import AccountControls from "#/lib/components/layout/AccountControls.svelte";
import { accessIssue, navigation as pages } from "#/lib/components/layout/navigation.ts";
import NotificationCenter from "#/lib/components/layout/NotificationCenter.svelte";
import QuickJump from "#/lib/components/layout/QuickJump.svelte";
import { noteActivity, session } from "#/lib/state/session.ts";

type Props = {
  children: Snippet;
};

let { children }: Props = $props();

const year = new Date().getFullYear();
let jumpOpen = $state(false);
const shortcut = /Mac|iPhone|iPad/.test(navigator.platform) ? "\u2318 K" : "Ctrl K";

function shortcutPressed(event: KeyboardEvent) {
  if (!(event.ctrlKey || event.metaKey) || event.altKey || event.shiftKey || event.key.toLowerCase() !== "k") return;
  if (
    !jumpOpen &&
    document.querySelector('[role="dialog"][data-state="open"], [role="alertdialog"][data-state="open"]')
  )
    return;
  event.preventDefault();
  if (!event.repeat) jumpOpen = !jumpOpen;
}

const navigation = $derived(pages.filter(({ href }) => !accessIssue(href, $session)));
const denied = $derived(accessIssue(page.url.pathname, $session));
const current = $derived(
  navigation.find(({ href }) => page.url.pathname === href || page.url.pathname.startsWith(href + "/"))?.href,
);
</script>

<svelte:window
  onpointerdown={noteActivity}
  onwheel={noteActivity}
  onkeydown={(event) => {
    noteActivity();
    shortcutPressed(event);
  }}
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
  {#snippet sidebarTools()}
    <button
      type="button"
      aria-haspopup="dialog"
      aria-keyshortcuts="Control+k Meta+k"
      onclick={() => (jumpOpen = true)}
      title={`Quick jump (${shortcut})`}
      class="mt-4 flex h-(--control-height-md) shrink-0 cursor-pointer items-center gap-2.5 rounded-control border border-border-subtle bg-white/3 px-2 text-label text-text-muted transition-colors hover:border-border-strong hover:text-text-primary"
    >
      <Search
        size={14}
        aria-hidden="true"
      />Quick jump
      <kbd
        aria-hidden="true"
        class="ml-auto rounded border border-border-subtle px-1.5 font-sans text-meta"
      >
        {shortcut}
      </kbd>
    </button>
  {/snippet}
  {#snippet sidebarFooter()}
    <a
      class="mb-2 ml-auto block w-fit px-2 text-meta text-text-disabled transition-colors duration-(--motion-fast) hover:text-text-secondary"
      href="https://trakkin.dev"
      title="Made by @eliasbenb"
    >
      &copy; {year}
    </a>
    {#if !$session?.authenticationDisabled}<div class="border-t border-border-subtle pt-3">
        <AccountControls />
      </div>{/if}
  {/snippet}
  {#snippet mobileActions()}
    <IconButton
      label="Quick jump"
      aria-haspopup="dialog"
      onclick={() => (jumpOpen = true)}
      icon={Search}
    />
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
  <QuickJump bind:open={jumpOpen} />
</WorkspaceShell>
