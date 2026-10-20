<script lang="ts">
import { getErrorMessage } from "$/lib/api/client";
import { setupPassword, setupWithoutAuthentication, verifySetup, type Credentials } from "$/lib/api/generated/client";
import AuthPanel from "$/lib/components/auth/AuthPanel.svelte";
import PasswordForm from "$/lib/components/auth/PasswordForm.svelte";
import { ArrowRight, LockOpen } from "@lucide/svelte";
import { AlertDialog, Button, Field, Notice, TextInput } from "@trakkin/svelte";

type Props = {
  canDisableAuthentication: boolean;
  oncomplete: () => Promise<void>;
};

let { canDisableAuthentication, oncomplete }: Props = $props();
let confirming = $state(false);
let disableError = $state("");
let step = $state<"code" | "password">("code");
let code = $state("");
let busy = $state(false);
let error = $state("");

async function verify(event: SubmitEvent) {
  event.preventDefault();
  if (busy) return;
  busy = true;
  error = "";
  try {
    await verifySetup({ code });
    step = "password";
  } catch (cause) {
    error = getErrorMessage(cause, "Could not verify the setup code.");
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
    disableError = getErrorMessage(cause, "Could not finish setup.");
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

<svelte:head><title>Set up Trakkin</title></svelte:head>

<AuthPanel
  step={step === "code" ? 1 : 2}
  title={step === "code" ? "Welcome to Trakkin" : "Create your administrator account"}
>
  {#if step === "code"}
    <p class="text-label leading-relaxed text-text-muted">Enter the setup code from your terminal.</p>
    {#if !window.isSecureContext}
      <Notice>Open Trakkin over HTTPS or on localhost before entering the setup code.</Notice>
    {:else}
      <form
        class="space-y-4"
        onsubmit={verify}
      >
        <Field label="Setup code"
          ><TextInput
            bind:value={code}
            autocomplete="one-time-code"
            spellcheck={false}
            autocapitalize="none"
            required
            disabled={busy}
          /></Field
        >
        {#if error}<Notice>{error}</Notice>{/if}
        <Button
          type="submit"
          class="w-full"
          variant="primary"
          loading={busy}
          disabled={!code.trim()}
          >Continue <ArrowRight
            size={15}
            aria-hidden="true"
          /></Button
        >
      </form>
    {/if}
  {:else}
    <PasswordForm
      label="Create account"
      onsave={create}
      onback={() => (step = "code")}
      bind:busy
    />
    {#if canDisableAuthentication}
      <div class="border-t border-border-subtle pt-4">
        <Button
          variant="ghost"
          class="w-full"
          icon={LockOpen}
          disabled={busy}
          onclick={() => {
            disableError = "";
            confirming = true;
          }}>Continue without sign-in</Button
        >
        <AlertDialog.Root bind:open={confirming}>
          <AlertDialog.Confirm
            title="Disable sign-in?"
            confirmLabel="Disable sign-in"
            {busy}
            error={disableError}
            onconfirm={disableAuthentication}
          >
            <span class="block">Anyone who can reach this server will have administrator access.</span>
            <span class="block"
              >To require sign-in later, set <code>TRAKKIN_APP_AUTH_ENABLED=true</code> and restart Trakkin.</span
            >
          </AlertDialog.Confirm>
        </AlertDialog.Root>
      </div>
    {/if}
  {/if}
</AuthPanel>
