<script lang="ts">
import { getErrorMessage } from "$/lib/api/client";
import type { Credentials } from "$/lib/api/generated/client";
import { Button, Field, Notice, TextInput } from "@trakkin/svelte";
import { onMount } from "svelte";

type Props = {
  label: string;
  onsave: (credentials: Credentials) => Promise<void>;
  onback: () => void;
  busy?: boolean;
};

let { label, onsave, onback, busy = $bindable(false) }: Props = $props();
const minimumLength = 8;
const hint = $props.id();
let confirmInput = $state<HTMLInputElement>();
let input = $state<HTMLInputElement>();
let username = $state("");
let password = $state("");
let confirmation = $state("");
let error = $state("");

onMount(() => input?.focus());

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
    await onsave({ username: username.trim(), password });
  } catch (cause) {
    error = getErrorMessage(cause, "Could not save your password.");
  } finally {
    busy = false;
  }
}
</script>

<form
  class="space-y-4"
  onsubmit={submit}
>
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
  <div class="space-y-1.5">
    <Field label="Password">
      <TextInput
        name="password"
        type="password"
        autocomplete="new-password"
        bind:value={password}
        minlength={minimumLength}
        aria-describedby={hint}
        disabled={busy}
        required
      />
    </Field>
    <p
      id={hint}
      class="text-meta text-text-muted"
    >
      Use at least {minimumLength} characters.
    </p>
  </div>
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
      disabled={busy}>Back</Button
    >
    <Button
      variant="primary"
      type="submit"
      loading={busy}>{label}</Button
    >
  </div>
</form>
