<script lang="ts">
import { Button, Field, Notice, TextInput } from "@trakkin/svelte";
import { onMount } from "svelte";
import { getErrorMessage } from "#/lib/api/client.ts";
import type { Credentials } from "#/lib/api/generated/client.ts";

type Props = {
  label: string;
  backLabel?: string;
  accountName?: string;
  verifyCurrent?: boolean;
  passwordLabel?: string;
  busy?: boolean;
  onsave: (credentials: Credentials, currentPassword: string) => Promise<void>;
  onback: () => void;
};

let {
  label,
  backLabel = "Back",
  accountName,
  verifyCurrent = false,
  passwordLabel = "Password",
  busy = $bindable(false),
  onsave,
  onback,
}: Props = $props();

const minLength = 8;
let username = $state("");
let currentPassword = $state("");
let password = $state("");
let confirmation = $state("");
let input = $state<HTMLInputElement>();
let passwordInput = $state<HTMLInputElement>();
let confirmInput = $state<HTMLInputElement>();
let error = $state("");

onMount(() => (input ?? passwordInput)?.focus());

async function submit(event: SubmitEvent) {
  event.preventDefault();
  if (busy) return;
  if (password !== confirmation) {
    error = "The passwords don't match.";
    confirmInput?.focus();
    confirmInput?.select();
    return;
  }
  busy = true;
  error = "";
  try {
    await onsave({ username: accountName ?? username.trim(), password }, currentPassword);
  } catch (cause) {
    error = getErrorMessage(cause, "Couldn't save your password.");
  } finally {
    busy = false;
  }
}
</script>

<form
  class="space-y-4"
  onsubmit={submit}
>
  {#if verifyCurrent}
    <Field label="Current password">
      <TextInput
        bind:ref={input}
        bind:value={currentPassword}
        name="current-password"
        type="password"
        autocomplete="current-password"
        disabled={busy}
        required
      />
    </Field>
  {:else if !accountName}
    <Field label="Username">
      <TextInput
        bind:ref={input}
        bind:value={username}
        name="username"
        autocomplete="username"
        autocapitalize="none"
        spellcheck={false}
        disabled={busy}
        required
      />
    </Field>
  {/if}
  <Field
    label={passwordLabel}
    description={`Use at least ${minLength} characters.`}
  >
    {#snippet children(hint)}
      <TextInput
        bind:ref={passwordInput}
        name="password"
        type="password"
        autocomplete="new-password"
        bind:value={password}
        minlength={minLength}
        aria-describedby={hint}
        disabled={busy}
        required
      />
    {/snippet}
  </Field>
  <Field label="Confirm password">
    <TextInput
      type="password"
      bind:ref={confirmInput}
      bind:value={confirmation}
      autocomplete="new-password"
      required
      disabled={busy}
    />
  </Field>
  {#if error}<Notice>{error}</Notice>{/if}
  <div class="flex justify-between gap-2 pt-1">
    <Button
      variant="ghost"
      onclick={onback}
      disabled={busy}
    >
      {backLabel}
    </Button>
    <Button
      variant="primary"
      type="submit"
      loading={busy}
    >
      {label}
    </Button>
  </div>
</form>
