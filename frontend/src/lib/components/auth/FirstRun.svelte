<script lang="ts">
import { page } from "$app/state";
import ArrowRight from "@lucide/svelte/icons/arrow-right";
import KeyRound from "@lucide/svelte/icons/key-round";
import LockOpen from "@lucide/svelte/icons/lock-open";
import { AlertDialog, Button, Field, Notice, TextInput } from "@trakkin/svelte";
import { getErrorMessage } from "#/lib/api/client.ts";
import {
  setupOidc,
  setupPassword,
  setupWithoutAuthentication,
  verifySetup,
  type Credentials,
} from "#/lib/api/generated/client.ts";
import AuthPanel from "#/lib/components/auth/AuthPanel.svelte";
import OidcForm from "#/lib/components/auth/OidcForm.svelte";
import PasswordForm from "#/lib/components/auth/PasswordForm.svelte";

type Props = {
  managed: boolean;
  canDisableAuthentication: boolean;
  oncomplete: () => Promise<void>;
};

let { managed, canDisableAuthentication, oncomplete }: Props = $props();

let dismissed = $state(false);
let confirming = $state(false);
let disableError = $state("");
let step = $state<"code" | "password" | "oidc">("code");
let code = $state("");
let busy = $state(false);
let error = $state("");
const failed = $derived(page.url.searchParams.get("signin") === "failed");

async function verify(event: SubmitEvent) {
  event.preventDefault();
  if (busy) return;
  busy = true;
  error = "";
  try {
    await verifySetup({ code });
    step = "password";
  } catch (cause) {
    error = getErrorMessage(cause, "Couldn't verify the setup code.");
  } finally {
    busy = false;
  }
}

async function disableAuthentication() {
  if (busy) return;
  busy = true;
  try {
    await setupWithoutAuthentication({ code });
    confirming = false;
    code = "";
    await oncomplete();
  } catch (cause) {
    disableError = getErrorMessage(cause, "Couldn't finish setup.");
  } finally {
    busy = false;
  }
}

async function create(credentials: Credentials) {
  await setupPassword({ code, credentials });
  code = "";
  await oncomplete();
}
</script>

<svelte:head>
  <title>Set up &middot; Trakkin</title>
</svelte:head>

<AuthPanel
  step={step === "code" ? 1 : 2}
  title={step === "code"
    ? "Welcome to Trakkin"
    : step === "password"
      ? "Create your administrator account"
      : "Set up OpenID Connect"}
>
  {#if !window.isSecureContext && !dismissed}
    <Notice
      tone="warning"
      dismiss={{ label: "Dismiss HTTP warning", onclick: () => (dismissed = true) }}
    >
      HTTP sends your setup code and password without encryption. Use HTTPS or localhost unless you trust this network.
    </Notice>
  {/if}
  {#if step === "code"}
    <p class="text-label leading-relaxed text-text-muted">Enter the setup code from your terminal or Docker logs.</p>
    <form
      class="space-y-4"
      onsubmit={verify}
    >
      <Field label="Setup code">
        <TextInput
          bind:value={code}
          autocomplete="one-time-code"
          spellcheck={false}
          autocapitalize="none"
          required
          disabled={busy}
        />
      </Field>
      {#if error}
        <Notice>{error}</Notice>
      {:else if failed}
        <Notice>Sign-in failed. Enter your setup code to try again.</Notice>
      {/if}
      <Button
        type="submit"
        class="w-full"
        variant="primary"
        loading={busy}
        disabled={!code.trim()}
      >
        Continue
        <ArrowRight
          size={15}
          aria-hidden="true"
        />
      </Button>
    </form>
  {:else if step === "password"}
    <PasswordForm
      label="Create account"
      onsave={create}
      onback={() => (step = "code")}
      bind:busy
    />
    <div class="border-t border-border-subtle pt-4">
      {#if window.isSecureContext}
        <Button
          variant="ghost"
          class="w-full"
          icon={KeyRound}
          disabled={busy}
          onclick={() => (step = "oidc")}
        >
          Use OpenID Connect instead
        </Button>
      {:else}
        <p class="text-label text-text-muted">Open Trakkin over HTTPS or on localhost to set up OpenID Connect.</p>
      {/if}
      {#if canDisableAuthentication}
        <Button
          variant="ghost"
          class="w-full"
          icon={LockOpen}
          disabled={busy}
          onclick={() => {
            disableError = "";
            confirming = true;
          }}
        >
          Continue without sign-in
        </Button>
        <AlertDialog.Root bind:open={confirming}>
          <AlertDialog.Confirm
            title="Disable sign-in?"
            confirmLabel="Disable sign-in"
            {busy}
            error={disableError}
            onconfirm={disableAuthentication}
          >
            <span class="block">Anyone who can reach this server will have administrator access.</span>
            <span class="block">
              To require sign-in later, set <code>TRAKKIN_APP_AUTH_ENABLED=true</code> and restart Trakkin.
            </span>
          </AlertDialog.Confirm>
        </AlertDialog.Root>
      {/if}
    </div>
  {:else}
    <OidcForm
      {managed}
      onconnect={(client) => setupOidc({ code, client: managed ? undefined : client })}
      onback={() => (step = "password")}
    />
  {/if}
</AuthPanel>
