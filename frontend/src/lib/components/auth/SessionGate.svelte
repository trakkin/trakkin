<script lang="ts">
import { resolve } from "$app/paths";
import { LoadingState, UnavailableState } from "@trakkin/svelte";
import { onMount, type Snippet } from "svelte";
import { getErrorMessage } from "#/lib/api/client.ts";
import { getSession } from "#/lib/api/generated/client.ts";
import { latestRequest } from "#/lib/api/latest-request.ts";
import FirstRun from "#/lib/components/auth/FirstRun.svelte";
import SignIn from "#/lib/components/auth/SignIn.svelte";
import { session, setSession, watchSignOut } from "#/lib/state/session.ts";

type Props = { children: Snippet };

let { children }: Props = $props();

const request = latestRequest();
let error = $state("");

onMount(() => {
  const stop = watchSignOut(resolve("/"), recheck);
  void refresh();
  return () => {
    request.cancel();
    stop?.();
  };
});

async function refresh() {
  const signal = request.start();
  error = "";
  try {
    const value = await getSession({ signal });
    if (!signal.aborted) setSession(value);
  } catch (cause) {
    if (!signal.aborted) error = getErrorMessage(cause, "Couldn't check your session.");
  }
}

function recheck() {
  setSession(undefined);
  void refresh();
}
</script>

<svelte:window
  onpageshow={(event) => {
    if (event.persisted) recheck();
  }}
/>

{#if $session?.user}
  {#key $session.user.id}
    {@render children()}
  {/key}
{:else}
  <main class="app-canvas grid h-dvh place-items-center overflow-auto p-3 sm:p-5">
    {#if error}
      <UnavailableState
        title="Session unavailable"
        description={error}
        onretry={refresh}
      />
    {:else if !$session}
      <LoadingState
        inline
        label="Checking session&hellip;"
      />
    {:else if $session.setupRequired}
      <FirstRun
        managed={$session.oidc}
        canDisableAuthentication={$session.canDisableAuthentication}
        oncomplete={refresh}
      />
    {:else}
      <SignIn methods={$session} />
    {/if}
  </main>
{/if}
