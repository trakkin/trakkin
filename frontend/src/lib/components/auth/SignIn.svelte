<script lang="ts">
import { page } from "$app/state";
import { Button, Field, Notice, TextInput } from "@trakkin/svelte";
import { getErrorMessage } from "#/lib/api/client.ts";
import { getSession, signIn, startOidc, type Session } from "#/lib/api/generated/client.ts";
import AuthPanel from "#/lib/components/auth/AuthPanel.svelte";
import { setSession } from "#/lib/state/session.ts";

type Props = { methods: Pick<Session, "oidc" | "password"> };

let { methods }: Props = $props();

let username = $state("");
let password = $state("");
let pending = $state<"password" | "oidc">();
let error = $state(page.url.searchParams.get("signin") === "failed" ? "OpenID Connect sign-in failed. Try again." : "");
const busy = $derived(!!pending);

async function submit(method: "password" | "oidc") {
  if (busy) return;
  pending = method;
  error = "";
  try {
    if (method === "oidc") {
      location.assign((await startOidc()).url);
      return;
    }
    await signIn({ username: username.trim(), password });
    const result = await getSession();
    if (!result.user) throw new Error("Couldn't save your session. Check that cookies are allowed and use HTTPS.");
    setSession(result);
  } catch (cause) {
    error = getErrorMessage(cause, "Couldn't sign in.");
  } finally {
    password = "";
    pending = undefined;
  }
}
</script>

<svelte:head>
  <title>Sign in &middot; Trakkin</title>
</svelte:head>

<AuthPanel title="Sign in to Trakkin">
  {#if error}<Notice>{error}</Notice>{/if}
  {#if methods.password}
    <form
      class="space-y-4"
      onsubmit={(event) => {
        event.preventDefault();
        void submit("password");
      }}
    >
      <Field label="Username">
        <TextInput
          name="username"
          autocomplete="username"
          autocapitalize="none"
          spellcheck={false}
          bind:value={username}
          disabled={busy}
          required
        />
      </Field>
      <Field label="Password">
        <TextInput
          type="password"
          name="password"
          autocomplete="current-password"
          bind:value={password}
          disabled={busy}
          required
        />
      </Field>
      <Button
        variant="primary"
        class="w-full"
        type="submit"
        loading={pending === "password"}
        disabled={busy}
      >
        Sign in
      </Button>
    </form>
  {/if}
  {#if methods.oidc}
    <Button
      class="w-full"
      variant={methods.password ? "secondary" : "primary"}
      loading={pending === "oidc"}
      disabled={busy}
      onclick={() => submit("oidc")}
    >
      Sign in with OpenID Connect
    </Button>
  {:else if !methods.password}
    <Notice>No sign-in method is available. Ask the administrator to check the server configuration.</Notice>
  {/if}
</AuthPanel>
