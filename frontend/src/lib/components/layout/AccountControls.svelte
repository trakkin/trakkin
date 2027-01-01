<script lang="ts">
import { resolve } from "$app/paths";
import CircleUser from "@lucide/svelte/icons/circle-user";
import { AccountMenu, AlertDialog } from "@trakkin/svelte";
import { getErrorMessage } from "#/lib/api/client.ts";
import { signOut } from "#/lib/api/generated/client.ts";
import { currentUser, signedOut } from "#/lib/state/session.ts";

type Props = { compact?: boolean };

let { compact = false }: Props = $props();

let busy = $state(false);
let error = $state("");
const name = $derived($currentUser?.name ?? "");

async function endSession() {
  if (busy) return;
  busy = true;
  error = "";
  try {
    await signOut();
    signedOut();
    location.replace(resolve("activity"));
  } catch (cause) {
    busy = false;
    error = getErrorMessage(cause, "Couldn't sign out.");
  }
}
</script>

{#snippet avatar()}
  <CircleUser
    size={15}
    aria-hidden="true"
  />
{/snippet}

<div class="shrink-0">
  <AccountMenu
    {name}
    {compact}
    avatar={compact ? avatar : undefined}
    disabled={busy}
    onsignout={endSession}
  >
    {#if compact}<p class="px-2 py-1.5 text-meta wrap-anywhere text-text-muted">{name}</p>{/if}
  </AccountMenu>
</div>

<AlertDialog.Root
  bind:open={
    () => !!error,
    (open) => {
      if (!open) error = "";
    }
  }
>
  <AlertDialog.Message title="Sign-out failed">{error}</AlertDialog.Message>
</AlertDialog.Root>
