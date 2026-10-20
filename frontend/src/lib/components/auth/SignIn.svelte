<script lang="ts">
import { getErrorMessage } from "$/lib/api/client";
import { getSession, login } from "$/lib/api/generated/client";
import AuthPanel from "$/lib/components/auth/AuthPanel.svelte";
import { setSession } from "$/lib/state/session";
import { Button, Field, Notice, TextInput } from "@trakkin/svelte";

let username = $state("");
let password = $state("");
let busy = $state(false);
let error = $state("");

async function signIn(event: SubmitEvent) {
  event.preventDefault();
  if (busy) return;
  busy = true;
  error = "";
  try {
    await login({ username: username.trim(), password });
    const result = await getSession();
    if (!result.user) throw new Error("Your session could not be saved. Check that cookies are allowed and use HTTPS.");
    setSession(result);
  } catch (cause) {
    error = getErrorMessage(cause, "Could not sign in.");
  } finally {
    password = "";
    busy = false;
  }
}
</script>

<svelte:head><title>Trakkin &middot; Sign in</title></svelte:head>

<AuthPanel title="Sign in to Trakkin">
  {#if error}<Notice>{error}</Notice>{/if}
  <form
    class="space-y-4"
    onsubmit={signIn}
  >
    <Field label="Username"
      ><TextInput
        name="username"
        autocomplete="username"
        autocapitalize="none"
        spellcheck={false}
        bind:value={username}
        disabled={busy}
        required
      /></Field
    >
    <Field label="Password"
      ><TextInput
        type="password"
        name="password"
        autocomplete="current-password"
        bind:value={password}
        disabled={busy}
        required
      /></Field
    >
    <Button
      variant="primary"
      class="w-full"
      type="submit"
      loading={busy}>Sign in</Button
    >
  </form>
</AuthPanel>
