<script lang="ts">
import { resolve } from "$app/paths";
import { AccountMenu } from "@trakkin/svelte";
import { getErrorMessage } from "#/lib/api/client.ts";
import { logout } from "#/lib/api/generated/client.ts";
import { currentUser, signedOut } from "#/lib/state/session.ts";

let error = $state("");
let signingOut = $state(false);

async function signOut() {
  if (signingOut) return;
  signingOut = true;
  error = "";
  try {
    await logout();
    signedOut();
    location.replace(resolve("activity"));
  } catch (cause) {
    signingOut = false;
    error = getErrorMessage(cause, "Couldn't sign out.");
  }
}
</script>

<AccountMenu
  name={$currentUser?.name ?? ""}
  disabled={signingOut}
  onsignout={signOut}
/>
{#if error}
  <p
    role="alert"
    class="mt-2 text-meta text-danger"
  >
    {error}
  </p>
{/if}
